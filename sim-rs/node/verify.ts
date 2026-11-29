// Verifies engine-rs fightSummary against the TS oracle (parity/oracle.ts runCase) and benchmarks.
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/node/verify.ts [n=1000]
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { runCase } from "../parity/oracle"
import type { FightCase as OracleCase } from "../parity/oracle"
import { fightSummary, runFights } from "./engine-rs"
import { fightSummary as tsFightSummary } from "../../engine"

const n = Number(process.argv[2] ?? 1000)
const file = process.argv[3] ?? "cases.jsonl"
const all = readFileSync(join(__dirname, "..", "parity", "data", file), "utf8").trim().split("\n").map((l) => JSON.parse(l)) as OracleCase[]
const cases = all.slice(0, n)
let supported = 0, agree = 0, agreeRed = 0
const bad: string[] = []
const rustStart = performance.now()
for (const fc of cases) {
  const scenario: any = { stage: fc.stage, rule: fc.rule ?? null }
  const kind = fc.pve ? "pve" : "player"
  const opts = { ghost: fc.ghost, tickMs: fc.tickMs }
  const mine = fightSummary(scenario, fc.blue, fc.red, fc.seed, false, kind, opts)
  if (mine.unsupported.length) continue
  supported++
  const ref = runCase(fc, fc.tickMs ?? 25, false)
  const refOutcome = ref.winner === "blue" ? "win" : ref.winner === "red" ? "loss" : "draw"
  if (refOutcome === mine.outcome && ref.ticks === mine.ticks && ref.weather === mine.weather) agree++
  else bad.push(`${fc.id}: rust ${mine.outcome}/${mine.ticks} oracle ${refOutcome}/${ref.ticks}`)
  if (kind === "player") {
    // the same fight seen from red (playerWasRed = true) must mirror it
    const red = fightSummary(scenario, fc.red, fc.blue, fc.seed, true, kind, opts)
    const mirror = { win: "loss", loss: "win", draw: "draw" }[mine.outcome]
    if (red.outcome === mirror && red.ticks === mine.ticks && red.remaining[0] === mine.remaining[1]) agreeRed++
    else bad.push(`${fc.id}: playerWasRed mirror mismatch`)
  } else agreeRed++
}
console.log(`cases ${cases.length}: fully supported ${supported}, oracle agreement ${agree}/${supported}, playerWasRed mirror ${agreeRed}/${supported} (${((performance.now() - rustStart) / 1000).toFixed(1)}s incl. oracle)`)
for (const b of bad.slice(0, 10)) console.log("  " + b)

async function bench() {
  const t0 = performance.now()
  const out = await runFights(all, 18)
  const dt = (performance.now() - t0) / 1000
  console.log(`addon runFights: ${out.length} fights in ${dt.toFixed(2)}s = ${(out.length / dt).toFixed(0)} fights/s (18 threads); fully supported ${out.filter((s) => !s.unsupported.length && !s.error).length}/${out.length}`)
  let t1 = performance.now()
  for (const fc of all.slice(0, 1000)) fightSummary({ stage: fc.stage, rule: fc.rule ?? null } as any, fc.blue, fc.red, fc.seed, false, fc.pve ? "pve" : "player", { ghost: fc.ghost, tickMs: fc.tickMs })
  let d1 = (performance.now() - t1) / 1000
  console.log(`addon fightSummary (sync, 1 thread): 1000 fights in ${d1.toFixed(2)}s = ${(1000 / d1).toFixed(0)} fights/s`)
  const m = Math.min(500, all.length)
  t1 = performance.now()
  for (const fc of all.slice(0, m)) tsFightSummary({ stage: fc.stage, rule: fc.rule ?? null } as any, fc.blue as any, fc.red as any, fc.seed, false, fc.pve ? "pve" : "player", { ghost: fc.ghost, tickMs: fc.tickMs })
  d1 = (performance.now() - t1) / 1000
  console.log(`TS engine.ts fightSummary: ${m} fights in ${d1.toFixed(2)}s = ${(m / d1).toFixed(0)} fights/s (single JS thread)`)
}
bench()
