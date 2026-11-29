import { runNativeTrainer } from "./native-train"
import { fork } from "node:child_process"
import { readFile, writeFile } from "node:fs/promises"
import { fight } from "../engine"
import type { Scenario, Side } from "../types"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"

type Capture = { seed: number; boards: [number, Side[]][]; codexStages: number[] }
type Source = { policy: string; seed: number; stage: number; side: Side }
type Task = { stage: number; source: number; anchor: number; seed: number }
type Row = { wins: number; losses: number; draws: number; errors: number }
type Policy = { name: string; captures: string[] }
type Band = { name: string; file: string; min: number; max: number }
type Manifest = { policies: Policy[]; bands: Band[]; stages: number[]; seedReplicates: number }
type Input = { source: Source[]; anchors: Side[]; tasks: Task[]; anchorBands: string[] }

const empty = (): Row => ({ wins: 0, losses: 0, draws: 0, errors: 0 })
const total = (row: Row) => row.wins + row.losses + row.draws
const summarize = (row: Row) => ({ ...row, bouts: total(row), score: total(row) ? (row.wins + 0.5 * row.draws) / total(row) : null })
const keyFor = (policy: string, band: string, stage: number, seed: number) => JSON.stringify([policy, band, stage, seed])

async function lineups(band: Band) {
  const records: { elo: number; units: { name: string; items: string[] }[] }[] = JSON.parse(await readFile(band.file, "utf8"))
  const columns = [3, 4, 2, 5, 1, 6, 0, 7]
  const result: Side[] = []
  for (const [index, record] of records.entries()) {
    if (!Number.isFinite(record.elo) || record.elo < band.min || record.elo > band.max ||
        !Array.isArray(record.units) || record.units.length < 5 || record.units.length > 10 ||
        record.units.some(unit => !Object.hasOwn(Pkm, unit.name) || !Array.isArray(unit.items) ||
          unit.items.some(item => !Object.hasOwn(Item, item)))) continue
    const units = record.units.map((unit, id) => {
      const pokemon = PokemonFactory.createPokemonFromName(unit.name as Pkm)
      return { ...unit, id: String(id), x: 0, y: pokemon.range <= 1 ? 3 : 1, bulk: pokemon.maxHP }
    }).sort((a, b) => b.bulk - a.bulk)
    const counts = [0, 0, 0, 0]
    for (const unit of units) {
      const index = counts[unit.y]++
      unit.x = columns[index % columns.length]
      if (index >= columns.length) unit.y = 2
    }
    result.push({ name: band.name + " public lineup " + (index + 1), elo: record.elo, units, items: [], level: units.length })
  }
  return result
}

function worker() {
  process.once("message", (input: Input) => {
    const rows: Record<string, Row> = {}
    const errors: string[] = []
    for (const task of input.tasks) {
      const source = input.source[task.source]
      const anchor = input.anchors[task.anchor]
      const key = keyFor(source.policy, input.anchorBands[task.anchor], task.stage, source.seed)
      const row = rows[key] ??= empty()
      const sc: Scenario = {
        id: "finish-sweep", label: "", hp: 100, gold: 0, stage: task.stage, player: source.side, opponent: anchor,
        shop: [], xp: 0, freeRolls: 0, additions: [], original: "", weather: "", rule: null, playerWasRed: false
      }
      for (const flip of [false, true]) {
        try {
          const result = fight(sc, source.side, anchor, task.seed, flip)
          if (result.outcome === "win") row.wins++
          else if (result.outcome === "loss") row.losses++
          else row.draws++
        } catch (error) {
          row.errors++
          if (errors.length < 5) errors.push((error as Error).message)
        }
      }
    }
    process.send!({ rows, errors }, () => process.disconnect())
  })
}

async function main() {
  const manifestFile = process.argv[2]
  const output = process.argv[3]
  const workerCount = Number(process.argv[4] ?? "8")
  if (!manifestFile || !output || !Number.isInteger(workerCount) || workerCount <= 0 || workerCount > 24) {
    throw new Error("Usage: finish-sweep.ts MANIFEST.json RESULT.json [workers, 1..24]")
  }
  const manifest: Manifest = JSON.parse(await readFile(manifestFile, "utf8"))
  if (!Number.isInteger(manifest.seedReplicates) || manifest.seedReplicates <= 0 ||
      !manifest.policies.length || !manifest.bands.length || !manifest.stages.length ||
      new Set(manifest.policies.map(p => p.name)).size !== manifest.policies.length ||
      new Set(manifest.bands.map(b => b.name)).size !== manifest.bands.length ||
      new Set(manifest.stages).size !== manifest.stages.length) throw new Error("Invalid sweep manifest")
  const bands = await Promise.all(manifest.bands.map(async band => ({ ...band, lineups: await lineups(band) })))
  if (bands.some(band => band.lineups.length === 0)) throw new Error("An anchor band has no usable lineups")
  const sourceGroups = await Promise.all(manifest.policies.map(async policy => {
    const captures: Capture[] = await Promise.all(policy.captures.map(async path => JSON.parse(await readFile(path, "utf8"))))
    if (!captures.length || new Set(captures.map(c => c.seed)).size !== captures.length) throw new Error("Missing or duplicate lobby seed for " + policy.name)
    const source = captures.flatMap(capture => capture.boards.flatMap(([stage, sides]) => !manifest.stages.includes(stage)
      ? [] : sides.map(side => ({ policy: policy.name, seed: capture.seed, stage, side }))))
    return { policy: policy.name, seeds: captures.map(c => c.seed), codexStages: captures.map(c => c.codexStages), source }
  }))
  const anchors = bands.flatMap(band => band.lineups)
  const anchorBands = bands.flatMap(band => band.lineups.map(() => band.name))
  const source = sourceGroups.flatMap(group => group.source)
  if (!source.length) throw new Error("No policy boards at requested stages")

  // The same relative board-seat index uses the same random streams under both
  // policies. Paired red/blue trials share a seed. Different lobby seeds,
  // stages, seats, reference compositions and repetitions get distinct seeds.
  const seeds = new Map<string, number>()
  const tasks: Task[][] = Array.from({ length: workerCount }, () => [])
  let distributed = 0
  for (const [index, board] of source.entries()) {
    for (let anchor = 0; anchor < anchors.length; anchor++) {
      for (let replicate = 0; replicate < manifest.seedReplicates; replicate++) {
        const key = JSON.stringify([board.seed, board.stage, board.side.name, anchor, replicate])
        if (!seeds.has(key)) seeds.set(key, 486023153 + seeds.size)
        tasks[distributed++ % workerCount].push({ stage: board.stage, source: index, anchor, seed: seeds.get(key)! })
      }
    }
  }

  const counts: Record<string, Row> = {}
  const errors: string[] = []
  const expected = distributed * 2
  let done = 0
  console.log(JSON.stringify({ status: "scheduled", bouts: expected, workers: workerCount, seedReplicates: manifest.seedReplicates }))
  await Promise.all(tasks.filter(batch => batch.length).map(batch => new Promise<void>((resolve, reject) => {
    const child = fork(process.argv[1], ["--worker"], { stdio: ["ignore", "ignore", "ignore", "ipc"] })
    child.once("error", reject)
    let received = false
    child.once("exit", (code, signal) => {
      if (!received) reject(new Error("Finish sweep worker exited without results: " + (signal ?? code)))
    })
    child.once("message", (result: { rows: Record<string, Row>; errors: string[] }) => {
      received = true
      for (const [key, row] of Object.entries(result.rows)) {
        const merged = counts[key] ??= empty()
        for (const metric of Object.keys(row) as (keyof Row)[]) merged[metric] += row[metric]
      }
      errors.push(...result.errors)
      done += batch.length * 2
      console.log(JSON.stringify({ status: "completed", scheduledBoutsFinished: done, expected }))
      resolve()
    })
    child.send({ source, anchors, anchorBands, tasks: batch } satisfies Input)
  })))
  const observations = Object.entries(counts).sort(([a], [b]) => a.localeCompare(b)).map(([key, counts]) => {
    const [policy, band, stage, sourceLobbySeed] = JSON.parse(key) as [string, string, number, number]
    return { policy, band, stage, sourceLobbySeed, ...summarize(counts) }
  })
  const aggregate = (rows: Row[]) => summarize(rows.reduce((out, row) => ({
    wins: out.wins + row.wins, losses: out.losses + row.losses, draws: out.draws + row.draws, errors: out.errors + row.errors
  }), empty()))
  const metrics = manifest.policies.flatMap(({ name: policy }) => bands.map(({ name: band }) => {
    const rows = observations.filter(row => row.policy === policy && row.band === band)
    return { policy, band, ...aggregate(rows), stages: manifest.stages.map(stage => ({ stage, ...aggregate(rows.filter(row => row.stage === stage)) })) }
  }))
  const result = {
    methodology: "Each simulated bout pairs a policy board captured from a full local lobby with a public human final composition under the local combat engine. Missing human positioning is reconstructed with melee front and ranged back. Stage 28 includes surviving bots only. Reusing bot and human lineups makes bout results correlated. The measured combat score cannot validate full-match Elo.",
    anchors: bands.map(band => ({ band: band.name, boards: band.lineups.length, recordedElo: [
      Math.min(...band.lineups.map(side => side.elo!)), Math.max(...band.lineups.map(side => side.elo!))
    ] })),
    sourcePolicies: sourceGroups.map(group => ({ policy: group.policy, seeds: group.seeds, codexStages: group.codexStages,
      boardsAtStages: Object.fromEntries(manifest.stages.map(stage => [stage, group.source.filter(s => s.stage === stage).length])) })),
    seedReplicates: manifest.seedReplicates, orientations: 2, matchedRandomSeeds: seeds.size,
    expectedBouts: expected, ...aggregate(metrics), metrics, perSourceLobby: observations, errorExamples: [...new Set(errors)]
  }
  await writeFile(output, JSON.stringify(result, null, 2) + "\n")
  console.log(JSON.stringify({ status: "finished", output, bouts: result.bouts, errors: result.errors, metrics }))
}

if (process.argv[2] === "--worker") worker()
else if (process.env.PAC_FLEET_REFERENCE !== "1") runNativeTrainer("--finish-sweep", process.argv.slice(2))
else void main().catch(error => { console.error(error); process.exitCode = 1 })
