import { runNativeTrainer } from "./native-train"
import { readFileSync } from "node:fs"
import { fight } from "../engine"
import type { Scenario, Side } from "../types"
import { humanFinals } from "./recorded-finals"

type FinalBoard = { policy: string; place: number; stage: number; side: Side }
type Match = { seed: number; finalBoards?: FinalBoard[]; finalRule?: string | null }
type Validation = { results: Match[] }
type Totals = { policy: string; bracket: string; wins: number; draws: number; losses: number;
  errors: number; boards: number; stageSum: number }
type Metrics = Omit<Totals, "stageSum"> & { bouts: number; averageFinalStage: number; score: number | null }
type BandResult = { band: string; humanFinals: number; metrics: Metrics[] }
const bracket = (place: number) => place <= 4 ? "top four" : "bottom four"

function main() {
  const [path, ...bands] = process.argv.slice(2)
  if (!path || !bands.length || bands.length % 4) {
    throw new Error("Usage: final-rank-holdout.ts VALIDATION.json NAME FINALS.json MIN_ELO MAX_ELO [more bands]")
  }
  const file: { validation: Validation[] } = JSON.parse(readFileSync(path, "utf8"))
  const results = file.validation[0].results
  if (results.some(match => match.finalBoards?.length !== 8)) throw new Error("A final board is missing. Run with --capture-finals.")
  const rows: BandResult[] = []
  for (let i = 0; i < bands.length; i += 4) {
    const [name, rosterFile, min, max] = bands.slice(i, i + 4)
    const humans = humanFinals(rosterFile, Number(min), Number(max))
    if (!humans.length) throw new Error("No human finals in " + name)
    const totals = new Map<string, Totals>()
    for (const [gameIndex, match] of results.entries()) for (const [seat, player] of match.finalBoards!.entries()) {
      const label = bracket(player.place)
      const key = player.policy + "/" + label
      const total = totals.get(key) ?? { policy: player.policy, bracket: label, wins: 0, draws: 0, losses: 0,
        errors: 0, boards: 0, stageSum: 0 }
      totals.set(key, total)
      total.boards++
      total.stageSum += player.stage
      for (const [humanIndex, opponent] of humans.entries()) {
        if (bracket(opponent.place) !== label) continue
        const scenario: Scenario = {
          id: "matched-final-place", label: "", stage: player.stage, hp: 100, gold: 0, shop: [], xp: 0,
          freeRolls: 0, additions: [], player: player.side, opponent: opponent.side, original: "", weather: "",
          rule: match.finalRule ?? null, playerWasRed: false
        }
        const battleSeed = match.seed ^ (gameIndex * 37 + seat * 523 + humanIndex * 401)
        for (const red of [false, true]) {
          try {
            const result = fight(scenario, player.side, opponent.side, battleSeed, red)
            total[result.outcome === "win" ? "wins" : result.outcome === "draw" ? "draws" : "losses"]++
          } catch {
            total.errors++
          }
        }
      }
    }
    rows.push({ band: name, humanFinals: humans.length, metrics: [...totals.values()].map(({ stageSum, ...row }) => {
      const bouts = row.wins + row.draws + row.losses
      return { ...row, bouts, averageFinalStage: stageSum / row.boards,
        score: bouts ? (row.wins + row.draws * 0.5) / bouts : null }
    }) })
  }
  console.log("PAC_FINAL_RANK=" + JSON.stringify({
    method: "Each bot's last prepared board is matched with public human final lineups in the same placement bracket. Each bout runs at the bot's last stage in both orientations. Human final positions and stages are unavailable. Matchups using the same boards are correlated.",
    fullLobbies: results.length, rows
  }))
}
if (process.env.PAC_FLEET_REFERENCE !== "1") runNativeTrainer("--final-rank-holdout", process.argv.slice(2))
else main()
