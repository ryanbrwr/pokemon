import { runNativeTrainer } from "./native-train"
import { fork } from "node:child_process"
import { readFileSync, writeFileSync, renameSync } from "node:fs"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { fight, seededRandom } from "../engine"
import type { Scenario, Side } from "../types"

type Record = { elo: number; place?: number; placement?: number; units: { name: Pkm; items: Item[] }[] }
type Board = { id: string; place: number; side: Side }
type Job = { high: Board; low: Board; seed: number }
type Result = { high: string; low: string; place: number; score: number; equalSize: boolean }

function load(file: string, prefix: string): Board[] {
  const seen = new Set<string>()
  return (JSON.parse(readFileSync(file, "utf8")) as Record[]).flatMap((row, i) => {
    const place = row.place ?? row.placement
    if (!Number.isInteger(place) || place! < 1 || place! > 8 || !Number.isFinite(row.elo)
        || !Array.isArray(row.units) || row.units.length < 5 || row.units.length > 10
        || row.units.some(unit => !(unit.name in Pkm) || !Array.isArray(unit.items) || unit.items.some(item => !(item in Item)))) return []
    const key = JSON.stringify(row.units.map(unit => [unit.name, [...unit.items].sort()]).sort())
    if (seen.has(key)) return []
    seen.add(key)
    const id = prefix + i
    const roster = row.units.map((unit, index) => {
      const p = PokemonFactory.createPokemonFromName(unit.name)
      return { ...unit, id: String(index), x: 0, y: p.range <= 1 ? 3 : 1, bulk: p.maxHP }
    }).sort((a, b) => b.bulk - a.bulk)
    const counters = [0, 0, 0, 0]
    const columns = [3, 4, 2, 5, 1, 6, 0, 7]
    const units = roster.map(({ bulk, ...unit }) => {
      const index = counters[unit.y]++
      return { ...unit, x: columns[index % columns.length], y: index >= columns.length ? 2 : unit.y }
    })
    return [{ id, place: place!, side: { name: id, elo: row.elo, units, items: [], level: units.length } }]
  })
}

function simulate(job: Job): Result {
  const { high, low, seed } = job
  const scenario: Scenario = {
    id: "board-calibration", label: "", stage: 28, hp: 100, gold: 0, shop: [], xp: 0, freeRolls: 0,
    additions: [], player: high.side, opponent: low.side, original: "", weather: "", rule: null, playerWasRed: false
  }
  let score = 0
  for (const offset of [0, 68111]) for (const red of [false, true]) {
    const { outcome } = fight(scenario, high.side, low.side, seed + offset, red)
    score += outcome === "win" ? 1 : outcome === "draw" ? .5 : 0
  }
  return { high: high.id, low: low.id, place: high.place, score: score / 4, equalSize: high.side.level === low.side.level }
}

function estimate(rows: Result[]) {
  const high = [...new Set(rows.map(row => row.high))]
  const low = [...new Set(rows.map(row => row.low))]
  if (!rows.length) return null
  const random = seededRandom(69816)
  const frequency = (ids: string[]) => {
    const counts = new Map<string, number>()
    for (const _ of ids) {
      const id = ids[Math.floor(random() * ids.length)]
      counts.set(id, (counts.get(id) ?? 0) + 1)
    }
    return counts
  }
  const samples: number[] = []
  for (let i = 0; i < 3500; i++) {
    const a = frequency(high)
    const b = frequency(low)
    let sum = 0
    let weight = 0
    for (const row of rows) {
      const count = (a.get(row.high) ?? 0) * (b.get(row.low) ?? 0)
      weight += count
      sum += count * row.score
    }
    if (weight) samples.push(sum / weight)
  }
  samples.sort((a, b) => a - b)
  return { score: rows.reduce((sum, row) => sum + row.score, 0) / rows.length,
    interval95: [samples[Math.floor(samples.length * .025)], samples[Math.floor(samples.length * .975)]],
    highBoards: high.length, lowBoards: low.length, boardPairs: rows.length, bouts: rows.length * 4 }
}

if (process.env.PAC_TRAIN_REFERENCE !== "1") {
  runNativeTrainer("--board-calibration", process.argv.slice(2))
} else if (process.argv.includes("--worker")) {
  process.once("message", (jobs: Job[]) => {
    try { process.send!({ results: jobs.map(simulate) }, () => process.disconnect()) }
    catch (error) { process.send!({ error: String(error) }, () => process.disconnect()) }
  })
} else void (async () => {
  const [path] = process.argv.slice(2)
  if (!path) throw new Error("Pass an output JSON filename.")
  const directory = "full-match/benchmark/"
  const low = load(directory + "ranked-finish-lineups.json", "reference-")
  const elite = load(directory + "elite-coach-lineups.json", "archive-")
  const fresh = load(directory + "fresh-ranked-elite-finishes.json", "fresh-")
  const jobs = [...elite, ...fresh].flatMap((high, index) => low.filter(against => against.place === high.place)
    .map((against, i) => ({ high, low: against, seed: (Math.imul(index + 1, 31819) + i * 4217) | 0 })))
  const rows = (await Promise.all(Array.from({ length: 12 }, (_, index) => new Promise<Result[]>((resolve, reject) => {
    const child = fork(process.argv[1], ["--worker"], { stdio: ["ignore", "ignore", "inherit", "ipc"] })
    child.once("message", (result: { results?: Result[]; error?: string }) =>
      result.results ? resolve(result.results) : reject(new Error(result.error)))
    child.once("error", reject)
    child.once("exit", code => { if (code !== 0) reject(new Error("Board calibration worker exited " + code)) })
    child.send(jobs.filter((_, position) => position % 12 === index))
  })))).flat()
  const groups = [
    { id: "archive", label: "1400–1495 archive vs 1100–1195" },
    { id: "fresh", label: "1451–1500 held-out boards vs 1100–1195" }
  ].map(group => {
    const matches = rows.filter(row => row.high.startsWith(group.id))
    return { ...group, ...estimate(matches), sameTeamSize: estimate(matches.filter(row => row.equalSize)) }
  })
  const report = { stage: 28, comparisons: groups, method: "Matched final placement, standard reconstructed positions, two seeds in both orientations. Resampled distinct boards separately on both sides. The archive records do not identify players, lobbies, original positions or match stages." }
  writeFileSync(path + ".tmp", JSON.stringify(report, null, 2) + "\n")
  renameSync(path + ".tmp", path)
  console.log(JSON.stringify(report))
})().catch(error => { console.error(error); process.exitCode = 1 })
