// Targeted corpus for abilities the main corpus barely casts (Z-moves, TM-only moves): each listed
// ability is put on random carriers via the Unit `skill` override, on random boards with items.
//
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-cases-skills.ts <out.jsonl> --skills=A,B,C [--per=8] [--seed=N]
import { writeFileSync } from "node:fs"
import PokemonFactory from "../../.upstream/app/models/pokemon-factory"
import { Pkm } from "../../.upstream/app/types/enum/Pokemon"
import { Ability } from "../../.upstream/app/types/enum/Ability"
import { CraftableItems, ItemComponents, Item } from "../../.upstream/app/types/enum/Item"
import { seededRandom } from "../../engine"
import type { Side, Unit } from "../../types"
import type { FightCase } from "./oracle"

const args = Object.fromEntries(process.argv.slice(3).map(a => a.replace(/^--/, "").split("=")))
const out = process.argv[2]
if (!out || !args.skills) throw new Error("usage: gen-cases-skills.ts <out.jsonl> --skills=A,B")
const random = seededRandom(Number(args.seed ?? 20261205))
const pick = <T>(xs: readonly T[]) => xs[Math.floor(random() * xs.length)]

const profiles = new Map<string, { name: string; range: number; skill: string }>()
for (const name of Object.values(Pkm)) {
  try {
    const p = PokemonFactory.createPokemonFromName(name as Pkm)
    profiles.set(name, { name, range: p.range, skill: p.skill })
  } catch { /* unbuildable placeholder entries */ }
}
const fighters = [...profiles.values()].filter(p => p.name !== Pkm.DEFAULT && p.skill !== Ability.DEFAULT)
const holdable = [...new Set<Item>([...ItemComponents, ...CraftableItems])]

function place(names: string[], items: string[][], skills: (string | undefined)[]): Unit[] {
  const order = names.map((name, i) => ({ name, i, range: profiles.get(name)?.range ?? 1 }))
    .sort((a, b) => a.range - b.range || a.i - b.i)
  const cells: [number, number][] = []
  for (const y of [3, 2, 1]) for (const x of [3, 4, 2, 5, 1, 6, 0, 7]) cells.push([x, y])
  return order.slice(0, cells.length).map((u, k) => ({
    id: "p" + u.i, name: u.name, x: cells[k][0], y: cells[k][1], items: items[u.i] ?? [],
    ...(skills[u.i] ? { skill: skills[u.i] } : {})
  }))
}
const side = (name: string, units: Unit[]): Side => ({ name, units, items: [], level: units.length })

const cases: FightCase[] = []
let n = 0
const per = Number(args.per ?? 8)
for (const skill of String(args.skills).split(",")) {
  if (!(skill in Ability)) throw new Error(`unknown ability ${skill}`)
  for (let k = 0; k < per; k++) {
    const blue = Array.from({ length: 4 + Math.floor(random() * 3) }, () => pick(fighters).name)
    const red = Array.from({ length: 4 + Math.floor(random() * 3) }, () => pick(fighters).name)
    const casters = 1 + Math.floor(random() * 2)
    const blueSkills = blue.map((_, i) => (i < casters ? skill : undefined))
    const redSkills = red.map((_, i) => (k % 2 === 1 && i === 0 ? skill : undefined))
    const itemsFor = (names: string[]) => names.map(() => (random() < 0.4 ? [pick(holdable)] : []))
    cases.push({
      id: `skill-${skill}-${String(n++).padStart(4, "0")}`,
      stage: 10 + Math.floor(random() * 20),
      seed: Math.floor(random() * 2 ** 31),
      blue: side("blue", place(blue, itemsFor(blue), blueSkills)),
      red: side("red", place(red, itemsFor(red), redSkills)),
      ...(n % 3 === 0 ? { tickMs: 16 } : {})
    })
  }
}
writeFileSync(out, cases.map(c => JSON.stringify(c)).join("\n") + "\n")
console.log(`wrote ${cases.length} cases to ${out}`)
