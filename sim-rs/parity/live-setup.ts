// Deterministic fidelity check: compares every entity as constructed by the live GameRoom with
// the same fight constructed by the oracle harness (before any tick runs).
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/live-setup.ts <live-cases.jsonl>
import { readFileSync } from "node:fs"
import { runCase } from "./oracle"
const COLS = ["name", "x", "y", "hp", "maxHP", "atk", "def", "speDef", "ap", "speed", "range", "critChance", "critPower", "shield", "pp", "dodge", "items", "effects", "types"]
const r6 = (v: number) => Math.round(v * 1e6) / 1e6
const cases = readFileSync(process.argv[2], "utf8").trim().split("\n").map(l => JSON.parse(l))
let same = 0, diff = 0, skipped = 0
const fields: Record<string, number> = {}
const examples: string[] = []
for (const c of cases) {
  if (!c.liveSetup) continue
  // RNG-driven setup (item rolls, random spawns) legitimately differs between two draws.
  const sides = [c.blue, c.red]
  if (sides.some((s: any) => s.units.some((u: any) => u.y > 0 && (u.items.includes("WONDER_BOX") || u.items.includes("GOLD_MASK") || u.passive === "PICKUP")))) { skipped++; continue }
  let mine: unknown[][][] = []
  let random = 0
  runCase(c, c.tickMs, false, (sim: any, rng: number) => {
    random = rng
    mine = [sim.blueTeam, sim.redTeam].map((team: any) => [...team.values()].map((e: any) =>
      [e.name, e.positionX, e.positionY, r6(e.hp), r6(e.maxHP), r6(e.atk), r6(e.def), r6(e.speDef), r6(e.ap), r6(e.speed),
        e.range, r6(e.critChance), r6(e.critPower), r6(e.shield), r6(e.pp), r6(e.dodge), [...e.items].sort().join(","),
        [...e.effects].sort().join(","), [...e.types].join(",")]))
    throw new Error("setup-only")
  })
  // The constructor always rolls stormLightningTimer (1 draw); anything beyond that is a random
  // setup choice (item rolls, clone picks, spawns) and is not comparable draw-for-draw.
  if (random > 1) { skipped++; continue }
  const live = c.liveSetup as unknown[][][]
  let ok = true
  for (const t of [0, 1]) {
    const a = live[t], b = mine[t] ?? []
    if (a.length !== b.length) { ok = false; fields["unitCount"] = (fields["unitCount"] ?? 0) + 1; if (examples.length < 12) examples.push(`${c.id} team ${t}: live ${a.map(u => u[0])} harness ${b.map(u => u[0])}`); continue }
    a.forEach((u, i) => u.forEach((v, j) => {
      if (JSON.stringify(v) !== JSON.stringify(b[i][j])) {
        ok = false; fields[COLS[j]] = (fields[COLS[j]] ?? 0) + 1
        if (examples.length < 12) examples.push(`${c.id} stage ${c.stage} ${u[0]}.${COLS[j]}: live ${v} harness ${b[i][j]}`)
      }
    }))
  }
  ok ? same++ : diff++
}
console.log(`fights with identical setup: ${same}, differing: ${diff}, skipped (random setup): ${skipped}`)
console.log("differing fields:", JSON.stringify(fields))
for (const e of examples) console.log("  " + e)
