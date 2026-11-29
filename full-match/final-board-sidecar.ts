import { runNativeTrainer } from "./native-train"
import { fork } from "node:child_process"
import { createHash } from "node:crypto"
import { readFileSync, renameSync, writeFileSync } from "node:fs"
import { fight, seededRandom } from "../engine"
import type { Scenario, Side } from "../types"
import { humanFinals } from "./recorded-finals"

type Final = { policy: string; place: number; stage: number; side: Side }
type Match = { seed: number; finalBoards: Final[] }
type Anchor = ReturnType<typeof humanFinals>[number]
type Job = { match: Match; mirror: number; anchors: Anchor[]; winnerAssignment?: { group: number; perBoard: number } }
type Row = { seed: number; anchor: number; policy: string; bracket: number; points: number; bouts: number }

const stage = 28
const bracketWeights = [.25, .25, .50]
const labels = ["1–2", "3–4", "5–8"]
const placementBracket = (place: number) => place <= 2 ? 0 : place <= 4 ? 1 : 2

function simulate({ match, mirror, anchors, winnerAssignment }: Job) {
  return match.finalBoards.flatMap((player, seat) => {
    const bracket = placementBracket(player.place)
    const targets = winnerAssignment
      ? Array.from({ length: winnerAssignment.perBoard }, (_, offset) =>
        ((winnerAssignment.group * 8 + seat) * winnerAssignment.perBoard + offset) % anchors.length)
      : anchors.flatMap((anchor, index) => placementBracket(anchor.place) === bracket ? [index] : [])
    return targets.map(index => {
      const anchor = anchors[index]
      const scenario: Scenario = {
        id: "final-board-sidecar", label: "", stage, hp: 100, gold: 0, shop: [], xp: 0, freeRolls: 0,
        additions: [], player: player.side, opponent: anchor.side, original: "", weather: "", rule: null, playerWasRed: false
      }
      let points = 0
      const repetitions = winnerAssignment ? 1 : 2
      for (let repetition = 0; repetition < repetitions; repetition++) {
        const seed = match.seed ^ (mirror * 65537 + seat * 523 + index * 401 + repetition * 8803)
        for (const red of [false, true]) {
          try {
            const { outcome } = fight(scenario, player.side, anchor.side, seed, red)
            points += outcome === "win" ? 1 : outcome === "draw" && !winnerAssignment ? .5 : 0
          } catch (error) {
            const detail = error instanceof Error ? error.stack ?? error.message : String(error)
            throw new Error(`Final-board combat failed for match ${match.seed}, mirror ${mirror}, seat ${seat}, ` +
              `anchor ${index}, battle seed ${seed}, red=${red}.\n${detail}`)
          }
        }
      }
      return { seed: match.seed, anchor: index, policy: player.policy, bracket, points, bouts: 2 * repetitions }
    })
  })
}

function weightedScore(rows: Row[][], weights: number[], seedWeights?: Map<number, number>, anchorWeights?: Map<number, number>) {
  let overall = 0
  for (const [bracket, games] of rows.entries()) {
    let points = 0, bouts = 0
    for (const row of games) {
      const multiplicity = (seedWeights?.get(row.seed) ?? (seedWeights ? 0 : 1)) *
        (anchorWeights?.get(row.anchor) ?? (anchorWeights ? 0 : 1))
      points += multiplicity * row.points
      bouts += multiplicity * row.bouts
    }
    if (!bouts) return null
    overall += weights[bracket] * points / bouts
  }
  return overall
}

function confidence(values: (number | null)[], seedPairs: number) {
  const sorted = values.filter((value): value is number => value !== null).sort((a, b) => a - b)
  return sorted.length >= 1000 && seedPairs >= 4 ? [
    sorted[Math.floor(sorted.length * .025)], sorted[Math.floor(sorted.length * .975)]
  ] : null
}

function summarize(rows: Row[], policy: string, matches: Match[], anchors: Anchor[], winnersOnly = false) {
  const boards = matches.flatMap(match => match.finalBoards.filter(board => board.policy === policy))
  const groups = labels.map((_, bracket) => rows.filter(row => row.policy === policy && row.bracket === bracket))
  const scoringGroups = winnersOnly ? [groups.flat()] : groups
  const weights = winnersOnly ? [1] : bracketWeights
  const score = weightedScore(scoringGroups, weights)
  const seedIds = [...new Set(matches.map(match => match.seed))]
  const anchorIds = labels.map((_, bracket) => anchors.flatMap((anchor, index) => placementBracket(anchor.place) === bracket ? [index] : []))
  const samplingGroups = winnersOnly ? [anchors.map((_, index) => index)] : anchorIds
  const random = seededRandom(541911)
  const sample = (ids: number[], weights: Map<number, number>) => {
    for (const _ of ids) {
      const index = ids[Math.floor(random() * ids.length)]
      weights.set(index, (weights.get(index) ?? 0) + 1)
    }
  }
  const values: (number | null)[] = []
  for (let i = 0; i < 3000; i++) {
    const seeds = new Map<number, number>()
    const recorded = new Map<number, number>()
    sample(seedIds, seeds)
    for (const group of samplingGroups) sample(group, recorded)
    values.push(weightedScore(scoringGroups, weights, seeds, recorded))
  }
  const interval95 = confidence(values, seedIds.length)
  const brackets = groups.map((group, index) => {
    const bouts = group.reduce((sum, row) => sum + row.bouts, 0)
    return { label: labels[index], boards: boards.filter(board => placementBracket(board.place) === index).length,
      anchors: winnersOnly ? new Set(group.map(row => row.anchor)).size : anchorIds[index].length, bouts, score: bouts ? group.reduce((sum, row) => sum + row.points, 0) / bouts : null }
  })
  return { values, stats: { id: policy, score, interval95, boards: boards.length, bouts: brackets.reduce((sum, row) => sum + row.bouts, 0), brackets } }
}

function readMatches(paths: string[]) {
  const groups = new Map<number, Match[]>()
  for (const file of paths) {
    const data = JSON.parse(readFileSync(file, "utf8"))
    const results: Match[] = data.validation?.[0]?.results
    if (!Array.isArray(results) || !results.length) throw new Error("Missing full-game validation results in " + file)
    for (const match of results) {
      if (!Number.isSafeInteger(match.seed) || match.finalBoards?.length !== 8
          || new Set(match.finalBoards.map(board => board.place)).size !== 8
          || match.finalBoards.some(board => !Number.isInteger(board.place) || board.place < 1 || board.place > 8)
          || match.finalBoards.filter(board => board.policy === "challenger").length !== 4
          || match.finalBoards.filter(board => board.policy === "incumbent").length !== 4) {
        throw new Error("A complete four-versus-four final board capture is missing in " + file)
      }
      const mirrors = groups.get(match.seed) ?? []
      mirrors.push(match)
      groups.set(match.seed, mirrors)
    }
  }
  if ([...groups.values()].some(matches => matches.length !== 2)) throw new Error("Each seed must have two mirrored full matches.")
  return groups
}

if (process.argv.includes("--worker")) {
  process.once("message", (jobs: Job[]) => {
    try { process.send!({ rows: jobs.flatMap(simulate) }, () => process.disconnect()) }
    catch (error) { process.send!({ error: String(error) }, () => process.disconnect()) }
  })
} else if (process.env.PAC_FLEET_REFERENCE !== "1") runNativeTrainer("--final-board-sidecar", process.argv.slice(2))
else void (async () => {
  const args = process.argv.slice(2)
  const argument = (key: string) => args.find(value => value.startsWith("--" + key + "="))?.split("=").slice(1).join("=")
  const [anchorPath, ...paths] = args.filter(value => !value.startsWith("--"))
  const winnersOnly = args.includes("--winners-only")
  const workers = Number(argument("workers") ?? "12")
  const perBoard = Number(argument("winners-per-board") ?? "16")
  const output = argument("output")
  const minElo = Number(argument("min-elo") ?? "1451")
  const maxElo = Number(argument("max-elo") ?? String(Number.MAX_SAFE_INTEGER))
  if (!anchorPath || !paths.length || !Number.isInteger(workers) || workers < 1 || workers > 24 || !Number.isSafeInteger(minElo) || !Number.isSafeInteger(maxElo) || minElo < 0 || minElo > maxElo || !Number.isInteger(perBoard) || perBoard < 1 || perBoard > 256) {
    throw new Error("Usage: final-board-sidecar.ts ANCHORS.json [--workers=12] [--output=RESULT] [--min-elo=1451] [--max-elo=MAX] [--winners-only] [--winners-per-board=16] VALIDATION.json ...")
  }
  const anchors = humanFinals(anchorPath, minElo, maxElo)
  const signatures = new Set<string>()
  const distinct = anchors.filter(({ side }) => {
    const key = JSON.stringify(side.units.map(unit => [unit.name, [...unit.items].sort()]).sort())
    if (signatures.has(key)) return false
    signatures.add(key)
    return true
  })
  if (winnersOnly && (distinct.length !== 256 || distinct.some(anchor => anchor.place !== 1) || 256 % perBoard)) {
    throw new Error("Winner evaluation requires 256 distinct first-place records and an even assignment of opponents.")
  }
  if (!winnersOnly && labels.some((_, i) => !distinct.some(anchor => placementBracket(anchor.place) === i))) {
    throw new Error("The recorded anchor set must cover all finish brackets.")
  }
  const hash = createHash("sha256").update(readFileSync(anchorPath))
  if (minElo !== 1451 || maxElo !== Number.MAX_SAFE_INTEGER) hash.update(JSON.stringify([minElo, maxElo]))
  const anchorSet = hash.digest("hex")
  const groups = readMatches(paths)
  if (winnersOnly) {
    if (groups.size * 8 * perBoard % distinct.length) throw new Error("Use enough seed pairs to balance every recorded winner.")
    const random = seededRandom(70621)
    for (let i = distinct.length - 1; i > 0; i--) {
      const j = Math.floor(random() * (i + 1))
      const value = distinct[i]
      distinct[i] = distinct[j]
      distinct[j] = value
    }
  }
  const jobs: Job[] = [...groups.values()].flatMap((mirrors, group) => mirrors.map((match, mirror) => ({
    match, mirror, anchors: distinct, ...(winnersOnly ? { winnerAssignment: { group, perBoard } } : {})
  })))
  const batchCount = Math.min(workers, jobs.length)
  const rows = (await Promise.all(Array.from({ length: batchCount }, (_, index) => new Promise<Row[]>((resolve, reject) => {
    const child = fork(process.argv[1], ["--worker"], { stdio: ["ignore", "ignore", "inherit", "ipc"] })
    child.once("message", (result: { rows?: Row[]; error?: string }) =>
      result.rows ? resolve(result.rows) : reject(new Error(result.error)))
    child.once("error", reject)
    child.once("exit", code => { if (code !== 0) reject(new Error("Final-board worker exited " + code)) })
    child.send(jobs.filter((_, position) => position % batchCount === index))
  })))).flat()
  const matches = jobs.map(job => job.match)
  if (winnersOnly) {
    for (const policy of ["challenger", "incumbent"]) {
      const coverage = new Map<number, number>()
      for (const row of rows) if (row.policy === policy) coverage.set(row.anchor, (coverage.get(row.anchor) ?? 0) + row.bouts)
      if (coverage.size !== distinct.length || new Set(coverage.values()).size !== 1) {
        throw new Error("Each policy must face all 256 recorded winners equally often.")
      }
    }
  }
  const challenger = summarize(rows, "challenger", matches, distinct, winnersOnly)
  const incumbent = summarize(rows, "incumbent", matches, distinct, winnersOnly)
  const gain = challenger.stats.score === null || incumbent.stats.score === null ? null : challenger.stats.score - incumbent.stats.score
  const delta = challenger.values.map((score, index) => {
    const reference = incumbent.values[index]
    return score === null || reference === null ? null : score - reference
  })
  const report = {
    version: 1, anchorSet, anchorCount: distinct.length, fullLobbies: matches.length, stage, seedPairs: groups.size,
    anchorElo: [Math.min(...distinct.map(anchor => anchor.side.elo!)), Math.max(...distinct.map(anchor => anchor.side.elo!))],
    ...(winnersOnly ? { winnersOnly, opponentsPerBoard: perBoard } : {}),
    methodology: winnersOnly
      ? "Every captured bot final faces an equally assigned subset of 256 recorded ladder winners in both orientations under standard stage-28 rules. Each policy faces every winner equally often. Scores count outright wins. Human positions are reconstructed."
      : "Final lineups from mirrored native matches face recorded ladder finals in the same finish bracket. The 1–2, 3–4 and 5–8 brackets weigh 25%, 25% and 50%. Both colors and two seeds are played under standard stage-28 rules. Human positions are reconstructed. Intervals resample mirrored lobbies and recorded boards. This measures final-board combat.",
    policies: [challenger.stats, incumbent.stats],
    challengerGain: { score: gain, interval95: confidence(delta, groups.size) }
  }
  if (output) {
    const temp = output + "." + process.pid + ".tmp"
    writeFileSync(temp, JSON.stringify(report, null, 2) + "\n")
    renameSync(temp, output)
  }
  console.log("PAC_HIGH_ELO_FINALS=" + JSON.stringify(report))
})().catch(error => { console.error(error); process.exitCode = 1 })
