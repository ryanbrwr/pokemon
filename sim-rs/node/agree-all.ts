// Informational: winner/ticks agreement of the Rust addon vs the TS oracle on every case,
// split by whether the Rust fight touched unported logic.
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { runCase } from "../parity/oracle"
import { runFights } from "./engine-rs"
async function main() {
  const file = process.argv[2] ?? "cases.jsonl"
  const cases = readFileSync(join(__dirname, "..", "parity", "data", file), "utf8").trim().split("\n").map((l) => JSON.parse(l))
  const rust = await runFights(cases, 18)
  const tally = { supported: [0, 0], unsupported: [0, 0] }
  cases.forEach((fc, i) => {
    const ref = runCase(fc, fc.tickMs ?? 25, false)
    const w = ref.winner === "blue" ? "win" : ref.winner === "red" ? "loss" : "draw"
    const k = rust[i].unsupported.length ? "unsupported" : "supported"
    tally[k][1]++
    if (w === rust[i].outcome && ref.ticks === rust[i].ticks) tally[k][0]++
  })
  console.log(file, JSON.stringify(tally))
}
main()
