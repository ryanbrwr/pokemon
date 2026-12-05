// Targeted ability cases: a random carrier is given `skill` (and a small maxPP so it casts
// several times) on a random board, for abilities the main corpus barely reaches (Z-moves,
// inline strategies, abilities only reachable through items).
//
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-ability-cases.ts <out.jsonl> ABILITY[,ABILITY...] [--per=6] [--seed=N]

import { writeFileSync } from "node:fs"
import PokemonFactory from "../../.upstream/app/models/pokemon-factory"
import { Pkm } from "../../.upstream/app/types/enum/Pokemon"
import { Ability } from "../../.upstream/app/types/enum/Ability"
import { seededRandom } from "../../engine"
import type { Side, Unit } from "../../types"
import type { FightCase } from "./oracle"

const out = process.argv[2]
const abilities = (process.argv[3] ?? "").split(",").filter(Boolean)
if (!out || abilities.length === 0) throw new Error("usage: gen-ability-cases.ts <out.jsonl> ABILITY[,ABILITY...]")
const args = Object.fromEntries(process.argv.slice(4).map(a => a.replace(/^--/, "").split("=")))
const random = seededRandom(Number(args.seed ?? 20261205))
const pick = <T>(xs: readonly T[]) => xs[Math.floor(random() * xs.length)]

const fighters: { name: string; range: number }[] = []
for (const name of Object.values(Pkm)) {
  try {
    const p = PokemonFactory.createPokemonFromName(name as Pkm)
    if (name !== Pkm.DEFAULT && p.skill !== Ability.DEFAULT && p.maxPP > 0) fighters.push({ name, range: p.range })
  } catch { /* unbuildable placeholder entries */ }
}

function place(units: Omit<Unit, "x" | "y">[]): Unit[] {
  const cells: [number, number][] = []
  for (const y of [3, 2, 1]) for (const x of [3, 4, 2, 5, 1, 6, 0, 7]) cells.push([x, y])
  return units.map((u, k) => ({ ...u, x: cells[k][0], y: cells[k][1] }))
}
const side = (name: string, units: Unit[]): Side => ({ name, units, items: [], level: units.length })

const cases: FightCase[] = []
let n = 0
const per = Number(args.per ?? 6)
for (const ability of abilities) {
  if (!(ability in Ability)) throw new Error(`unknown ability ${ability}`)
  for (let k = 0; k < per; k++) {
    const carrier = pick(fighters)
    const stars = 1 + Math.floor(random() * 4)
    const blue = place([
      { id: "c", name: carrier.name, items: [], skill: ability, stars, stats: { maxPP: 30 + Math.floor(random() * 40) } },
      ...Array.from({ length: 3 }, (_, i) => ({ id: "a" + i, name: pick(fighters).name, items: [] }))
    ])
    const red = place(Array.from({ length: 2 + Math.floor(random() * 4) }, (_, i) => ({ id: "e" + i, name: pick(fighters).name, items: [] })))
    cases.push({
      id: `ability-${ability}-${String(n++).padStart(4, "0")}`,
      stage: 10 + Math.floor(random() * 20),
      seed: Math.floor(random() * 2 ** 31),
      blue: side("blue", blue),
      red: side("red", red),
      ...(k % 3 === 2 ? { tickMs: 16 } : {})
    } as FightCase)
  }
}
writeFileSync(out, cases.map(c => JSON.stringify(c)).join("\n") + "\n")
console.error(`wrote ${cases.length} cases to ${out}`)
