// Checks that the oracle harness reproduces live GameRoom fights: for each captured live fight,
// replays the captured boards with K seeds and tests whether live outcomes are consistent with
// the harness's outcome probabilities (calibration), and whether weather is recomputed identically.
//
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/live-fidelity.ts <live-cases.jsonl> [K=8]
import { readFileSync } from "node:fs"
import { runCase, type FightCase } from "./oracle"

const [path, kArg] = process.argv.slice(2)
const K = Number(kArg ?? 8)
const cases = readFileSync(path, "utf8").trim().split("\n").map(l => JSON.parse(l)) as (FightCase & { liveWinner: string; liveWeather: string; pve: boolean; ghost: boolean })[]
let weatherMismatch = 0, errors = 0, n = 0, brier = 0, nll = 0
const bins = Array.from({ length: 5 }, () => ({ n: 0, p: 0, won: 0 }))
const byKind: Record<string, { n: number; p: number; won: number }> = {}
const surprises: string[] = []
const rows: unknown[] = []
for (const c of cases) {
  if (!c.liveWinner) continue
  let wins = 0, draws = 0, weather = ""
  for (let k = 0; k < K; k++) {
    const t = runCase({ ...c, seed: (c.seed + k * 2654435761) % 2147483647 }, c.tickMs, false)
    if (t.error) { errors++; break }
    weather = t.weather
    if (t.winner === "blue") wins++; else if (t.winner === "draw") draws++
  }
  if (weather && weather !== c.liveWeather) { weatherMismatch++; console.log(`weather ${c.id} stage ${c.stage}: harness ${weather} live ${c.liveWeather}`) }
  if (process.env.FIDELITY_DUMP) rows.push({ id: c.id, stage: c.stage, kind: c.pve ? "pve" : c.ghost ? "ghost" : "pvp", wins, draws, K, live: c.liveWinner, rule: c.rule })
  // Raw P(blue wins) for calibration sums; a clipped copy only for the log score.
  const p = wins / K
  const won = c.liveWinner === "blue" ? 1 : 0
  n++; brier += (p - won) ** 2; nll -= Math.log(Math.min(1 - 1e-3, Math.max(1e-3, won ? p : 1 - p)))
  const bin = bins[Math.min(4, Math.floor(p * 5))]; bin.n++; bin.p += p; bin.won += won
  const kind = c.pve ? "pve" : c.ghost ? "ghost" : "pvp"
  byKind[kind] ??= { n: 0, p: 0, won: 0 }; byKind[kind].n++; byKind[kind].p += p; byKind[kind].won += won
  if ((wins === K && !won) || (wins === 0 && won)) surprises.push(`${c.id} stage ${c.stage} ${kind}: harness blue ${wins}/${K}, live ${c.liveWinner}`)
}
console.log(`live fights ${n}, harness errors ${errors}, weather mismatches ${weatherMismatch}`)
console.log(`brier ${(brier / n).toFixed(4)}  nll ${(nll / n).toFixed(4)}`)
console.log("calibration (harness P(blue win) bin → expected vs live wins):")
for (const [i, b] of bins.entries()) if (b.n) console.log(`  [${(i / 5).toFixed(1)}-${((i + 1) / 5).toFixed(1)}) n=${b.n}  expected ${(b.p).toFixed(1)}  live ${b.won}  z=${((b.won - b.p) / Math.sqrt(Math.max(1, b.p * (1 - b.p / b.n)))).toFixed(2)}`)
for (const [kind, b] of Object.entries(byKind)) console.log(`  ${kind}: n=${b.n} expected ${b.p.toFixed(1)} live ${b.won}`)
console.log(`unanimous-but-wrong: ${surprises.length}`)
for (const s of surprises.slice(0, 15)) console.log("  " + s)
if (process.env.FIDELITY_DUMP) require("node:fs").writeFileSync(process.env.FIDELITY_DUMP, JSON.stringify(rows))
