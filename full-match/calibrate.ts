import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { fight } from "../engine"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { captureSide, readScenarios } from "../replays"
import type { Scenario, Side } from "../types"
import { activeRooms, TrainingRoom } from "./room"
import { TARGET_ELO } from "./rating"
import { mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises"
import { homedir, tmpdir } from "node:os"
import { join } from "node:path"
import { spawn } from "node:child_process"

const args = process.argv.slice(2)
const finishHistory = args.find(arg => arg.startsWith("--finish-history="))?.slice(17)
const target = Number(args.find(arg => arg.startsWith("--target="))?.slice(9) ?? TARGET_ELO)
if (!Number.isSafeInteger(target) || target < 600 || target > 2200) throw new Error("Use --target=600..2200")
const finishStages = [...new Set((args.find(arg => arg.startsWith("--finish-stages="))?.slice(16)
  ?? args.find(arg => arg.startsWith("--finish-stage="))?.slice(15) ?? "24").split(",").map(Number))].sort((a, b) => a - b)
if (finishStages.some(stage => !Number.isInteger(stage) || stage < 20 || stage > 32)) throw new Error("Use --finish-stages=24,28 with stages in 20..32")
const stages = finishHistory ? finishStages : [6, 10, 15, 20, 24]
const withCodex = args.includes("--codex")
const referenceSet = args.find(arg => arg.startsWith("--reference="))?.slice(12) ?? "all"
if (!["all", "holdout", "tune"].includes(referenceSet)) throw new Error("Use --reference=all, holdout, or tune")
const runs = Number(args.find(arg => arg.startsWith("--runs="))?.slice(7) ?? 3)
const parallel = Number(args.find(arg => arg.startsWith("--parallel="))?.slice(11) ?? 1)
const collectFile = args.find(arg => arg.startsWith("--collect-file="))?.slice(15)
const capturedBoardFiles = args.filter(arg => arg.startsWith("--captured-boards=")).map(arg => arg.slice(18))
const seedBase = Number(args.find(arg => arg.startsWith("--seed="))?.slice(7) ?? 100)
if (!Number.isInteger(parallel) || parallel < 1 || parallel > 8) throw new Error("Use --parallel=1..8")
if (!Number.isInteger(runs) || runs < 1 || runs > 20 || !Number.isSafeInteger(seedBase)) throw new Error("Use --runs=1..20 and an integer --seed")
const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms))
function rng(seed: number) {
  return () => {
    seed = (seed + 0x6D2B79F5) | 0
    let value = Math.imul(seed ^ (seed >>> 15), 1 | seed)
    value = (value + Math.imul(value ^ (value >>> 7), 61 | value)) ^ value
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296
  }
}
async function finalLineups(file: string): Promise<Map<number, Side[]>> {
  const records: { elo: number; units: { name: string; items: string[] }[] }[] = JSON.parse(await readFile(file, "utf8"))
  const columns = [3, 4, 2, 5, 1, 6, 0, 7]
  const sides: Side[] = []
  for (const [index, record] of records.entries()) {
    if (!Number.isFinite(record.elo) || Math.abs(record.elo - target) > 50
      || !Array.isArray(record.units) || record.units.length < 5 || record.units.length > 10
      || record.units.some(unit => !Object.hasOwn(Pkm, unit.name) || !Array.isArray(unit.items)
        || unit.items.some(item => !Object.hasOwn(Item, item)))) continue
    const units = record.units.map((unit, i) => {
      const pokemon = PokemonFactory.createPokemonFromName(unit.name as Pkm)
      return { ...unit, id: String(i), y: pokemon.range <= 1 ? 3 : 1, x: 0, bulk: pokemon.maxHP }
    }).sort((a, b) => b.bulk - a.bulk)
    const count = [0, 0, 0, 0]
    for (const unit of units) {
      const i = count[unit.y]++
      unit.x = columns[i % 8]
      if (i >= 8) unit.y = 2
    }
    sides.push({ name: "Public ranked lineup " + (index + 1), elo: record.elo, units, items: [], level: units.length })
  }
  return new Map(finishStages.map(stage => [stage, sides]))
}

async function references() {
  if (finishHistory) return finalLineups(finishHistory)
  const directory = join(homedir(), "Downloads")
  const explicit = args.filter(arg => arg.startsWith("--replay=")).map(arg => arg.slice(9))
  const files = explicit.length ? explicit : (await readdir(directory))
    .filter(name => /^replay-[\w.-]+\.colreplay$/.test(name)).sort().reverse().slice(0, 5).map(name => join(directory, name))
  const refs = new Map<number, Side[]>()
  const selected = referenceSet === "holdout" ? files.slice(0, 1) : referenceSet === "tune" ? files.slice(1) : files
  for (const [index, file] of selected.entries()) {
    const scenarios = await readScenarios(await readFile(file), String(index), "")
    for (const s of scenarios) {
      if (!stages.includes(s.stage) || s.opponent.role === "BOT" || s.player.role === "BOT") continue
      const candidates = refs.get(s.stage) ?? []
      for (const side of [s.player, s.opponent]) {
        if (Number.isFinite(side.elo) && side.elo! >= 875 && side.elo! <= 1350) candidates.push(side)
      }
      refs.set(s.stage, candidates)
    }
  }
  return refs
}

async function collect(seed: number) {
  const nativeRandom = Math.random
  Math.random = rng(seed)
  const { roomId } = await matchMaker.createRoom("training", { key: "calibration-" + crypto.randomUUID(), agents: withCodex, headless: true })
    .catch(error => { Math.random = nativeRandom; throw error })
  const room = activeRooms.get(roomId)!
  room.setSimulationInterval()
  const boards = new Map<number, Side[]>()
  const codexStages: number[] = []
  const fallbackStages: number[] = []
  const townClaims: Record<number, number> = {}
  const nativeTimeout = globalThis.setTimeout
  // Discard the client-only portal animation delay when driving the headless room.
  // The combat timer, matching, shops, income and opponent policies are unchanged.
  globalThis.setTimeout = ((callback: (...args: any[]) => void, delay?: number, ...args: any[]) => {
    if (delay === 2500) { queueMicrotask(() => callback(...args)); return }
    return nativeTimeout(callback, delay, ...args)
  }) as typeof setTimeout
  try {
    for (let rounds = 0; rounds < 8000 && !room.state.gameFinished && room.state.stageLevel <= stages.at(-1)!; rounds++) {
      const state = room.state
      if (state.phase === GamePhaseState.PICK) {
        room.tick(16)
        if (room.generating) {
          while (room.generating) await pause(70)
          const output = room.policy.startsWith("Codex policies · stage ") ? codexStages : fallbackStages
          output.push(state.stageLevel)
          console.log("Policy stage", state.stageLevel, room.policy)
        }
        if (stages.includes(state.stageLevel) && !boards.has(state.stageLevel)) {
          boards.set(state.stageLevel, room.opponents().filter(p => room.getTeamSize(p.board) >= 3).map(captureSide))
          if (args.includes("--diagnostics") && state.stageLevel >= 15) {
            console.log("Board diagnostics", state.stageLevel, room.opponents().map(p => ({
              gold: p.money, xp: p.experienceManager.experience, level: p.experienceManager.level,
              field: [...p.board.values()].filter(u => u.positionY > 0).map(u => u.name + (u.items.size ? "(" + [...u.items].join("/") + ")" : "")),
              choices: [...p.choices].map(c => c.type), bench: [...p.board.values()].filter(u => u.positionY === 0).map(u => u.name)
            })))
          }
        }
      }
      if (state.phase === GamePhaseState.TOWN) {
        const claimed = room.opponents().filter(player => {
          const avatar = state.avatars.get(player.id)
          return !!(avatar?.itemId || avatar?.portalId)
        }).length
        townClaims[state.stageLevel] = Math.max(townClaims[state.stageLevel] ?? 0, claimed)
        room.townTicks = 2500
      } else room.advance()
      room.tick(16)
      await Promise.resolve()
    }
  } finally {
    globalThis.setTimeout = nativeTimeout
    Math.random = nativeRandom
    await room.disconnect()
  }
  return { boards, codexStages, fallbackStages, townClaims }
}

type Trial = Awaited<ReturnType<typeof collect>> & { seed?: number }

async function withServer<T>(run: () => Promise<T>) {
  const app = new Server({ transport: new WebSocketTransport(), greet: false })
  app.define("training", TrainingRoom)
  await app.listen(0, "127.0.0.1")
  try { return await run() }
  finally { await app.gracefullyShutdown(false) }
}

async function collectTrials() {
  if (capturedBoardFiles.length) return Promise.all(capturedBoardFiles.map(async path => {
    const trial = JSON.parse(await readFile(path, "utf8"))
    if (!Array.isArray(trial.boards) || !Array.isArray(trial.codexStages) || !Array.isArray(trial.fallbackStages)) {
      throw new Error("Invalid captured boards file " + path)
    }
    return { ...trial, boards: new Map(trial.boards) } as Trial
  }))
  if (parallel === 1 || runs === 1) {
    return withServer(async () => {
      const trials: Trial[] = []
      for (let index = 0; index < runs; index++) trials.push(await collect(seedBase + index))
      return trials
    })
  }
  const folder = await mkdtemp(join(tmpdir(), "pac-calibration-"))
  const trials: Trial[] = []
  let index = 0
  try {
    const workers = Array.from({ length: Math.min(parallel, runs) }, async () => {
      while (index < runs) {
        const i = index++
        const seed = seedBase + i
        const path = join(folder, "trial-" + i + ".json")
        const flags = [
          "--seed=" + seed, "--collect-file=" + path,
          ...(withCodex ? ["--codex"] : []),
          ...(finishHistory ? ["--finish-history=" + finishHistory, "--finish-stages=" + finishStages.join(",")] : [])
        ]
        await new Promise<void>((resolve, reject) => {
          const child = spawn(process.execPath, [...process.execArgv, process.argv[1], ...flags],
            { stdio: ["ignore", "ignore", "inherit"] })
          child.on("error", reject)
          child.on("exit", code => code === 0 ? resolve() : reject(new Error("Calibration failed at seed " + seed)))
        })
        const trial = JSON.parse(await readFile(path, "utf8"))
        trials[i] = { ...trial, boards: new Map(trial.boards) }
        console.log("Seed", seed, "finished. Codex stages", trial.codexStages, "fallback stages", trial.fallbackStages)
      }
    })
    const status = await Promise.allSettled(workers)
    for (const result of status) if (result.status === "rejected") throw result.reason
    return trials
  } finally {
    await rm(folder, { recursive: true, force: true })
  }
}

async function main() {
  if (collectFile) {
    const trial = await withServer(() => collect(seedBase))
    await writeFile(collectFile, JSON.stringify({ ...trial, seed: seedBase, boards: [...trial.boards] }))
    return
  }
  const refs = await references()
  if (![...refs.values()].some(boards => boards.length)) throw new Error(finishHistory ? "No usable human finish lineups within 50 Elo of " + target : "No usable ranked human boards in the selected data.")
  const ratings = (finishHistory ? (refs.get(finishStages[0]) ?? []) : [...refs.values()].flat()).map(side => side.elo!)
  const reference = finishHistory ? "Public human ranked end-of-game lineups with reconstructed positioning" : "Human ladder boards from local replays"
  console.log(reference, ratings.length, "Elo range:", Math.min(...ratings), "to", Math.max(...ratings))

  const byStage = new Map<number, { samples: number; points: number; referenceElo: number }>()
  const ratingsByTrial: number[] = []
  const policyCalls: { seed: number; codexStages: number[]; fallbackStages: number[]; townClaims: Record<number, number> }[] = []
  const boardLevels: Record<number, { boards: number; levelNine: number; levels: number }> = {}
  const trials = await collectTrials()
  for (const [run, trial] of trials.entries()) {
    const seed = trial.seed ?? seedBase + run
    const { boards, codexStages, fallbackStages, townClaims } = trial
    policyCalls.push({ seed, codexStages, fallbackStages, townClaims })
    for (const [stage, local] of boards) {
      const census = boardLevels[stage] ?? { boards: 0, levelNine: 0, levels: 0 }
      census.boards += local.length
      census.levelNine += local.filter(board => (board.level ?? 0) >= 9).length
      census.levels += local.reduce((sum, board) => sum + (board.level ?? 0), 0)
      boardLevels[stage] = census
      const values = (measure: (board: Side) => number) => (local.reduce((sum, board) => sum + measure(board), 0) / Math.max(1, local.length)).toFixed(1)
      console.log("Stage", stage, "agent boards:", local.length, "mean level", values(b => b.level ?? 0),
        "stars", values(b => b.units.filter(u => u.y > 0).reduce((n, u) => n + (u.stars ?? 1), 0)),
        "equipped", values(b => b.units.filter(u => u.y > 0).reduce((n, u) => n + u.items.length, 0)))
      const combined = byStage.get(stage) ?? { samples: 0, points: 0, referenceElo: 0 }
      for (const reference of refs.get(stage) ?? []) {
        for (const [index, board] of local.entries()) {
          const sc: Scenario = {
            id: "calibration", label: "", hp: 100, gold: 0, stage, player: board, opponent: reference,
            shop: [], xp: 0, freeRolls: 0, additions: [], original: "", weather: "", rule: null, playerWasRed: false
          }
          for (const flip of [false, true]) {
            try {
              const r = fight(sc, board, reference, stage * 397 + index + run * 239, flip)
              combined.samples++
              combined.points += r.outcome === "win" ? 1 : r.outcome === "draw" ? 0.5 : 0
              combined.referenceElo += reference.elo!
              ratingsByTrial.push(reference.elo!)
            } catch (error) { console.warn((error as Error).message) }
          }
        }
      }
      byStage.set(stage, combined)
    }
  }

  const summary = [...byStage].filter(([, s]) => s.samples > 0).map(([stage, s]) => ({ stage, samples: s.samples, score: s.points / s.samples, referenceElo: s.referenceElo / s.samples }))
  const total = summary.reduce((sum, round) => sum + round.samples, 0)
  const score = summary.reduce((sum, round) => sum + round.samples * round.score, 0) / total
  const referenceElo = summary.reduce((sum, round) => sum + round.samples * round.referenceElo, 0) / total
  if (!Number.isFinite(score)) throw new Error("No usable calibration fights")
  const regularized = (score * total + 4) / (total + 8)
  // Find a single rating with the observed mean score against the fixed
  // distribution of ladder ratings. This is a combat proxy for full-game Elo.
  let low = 0
  let high = 2500
  for (let i = 0; i < 30; i++) {
    const mid = (low + high) / 2
    const expected = ratingsByTrial.reduce((sum, elo) => sum + 1 / (1 + 10 ** ((elo - mid) / 400)), 0) / total
    if (expected < regularized) low = mid
    else high = mid
  }
  const expectedAtTarget = ratingsByTrial.reduce((sum, elo) => sum + 1 / (1 + 10 ** ((elo - target) / 400)), 0) / total
  const result = {
    expectedAtTarget,
    target, referenceSet: finishHistory ? "finish-history" : referenceSet, humanBoards: ratings.length, policy: policyCalls.some(call => call.codexStages.length > 0) ? "codex" : "local", policyCalls, benchmarkEstimate: Math.round((low + high) / 2), score, samples: total,
    reference,
    referenceElo, referenceRange: [Math.min(...ratings), Math.max(...ratings)], boardLevels, byStage: summary
  }
  console.log(JSON.stringify(result, null, 2))
  const output = args.find(arg => arg.startsWith("--output="))?.slice(9)
  if (output || args.includes("--write")) await writeFile(output ?? "full-match/calibration.json", JSON.stringify(result, null, 2) + "\n")
}
void main().catch(error => { console.error(error); process.exit(1) })
