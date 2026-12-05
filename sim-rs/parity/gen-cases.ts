// Builds the parity corpus: deterministic fight cases that together exercise every
// Pokémon, ability, passive and holdable item at least once, plus real ranked boards.
//
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-cases.ts <out.jsonl> [--per-unit=1] [--real=400] [--items=2]
//        [--real7=600] [--v7-boards=full-match/benchmark/v7-scraped-boards.json]
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import PokemonFactory from "../../.upstream/app/models/pokemon-factory"
import { Pkm } from "../../.upstream/app/types/enum/Pokemon"
import { Ability } from "../../.upstream/app/types/enum/Ability"
import { CraftableItems, ItemComponents, Item, Berries, SynergyStones, Tools, AtlasItems, WeatherRocks, TMs, ZCrystals, TeraShards, FossilStones } from "../../.upstream/app/types/enum/Item"
import { seededRandom } from "../../engine"
import type { Side, Unit } from "../../types"
import type { FightCase } from "./oracle"

const root = join(__dirname, "..", "..")
const args = Object.fromEntries(process.argv.slice(3).map(a => a.replace(/^--/, "").split("=")))
const out = process.argv[2]
if (!out) throw new Error("usage: gen-cases.ts <out.jsonl>")
const random = seededRandom(Number(args.seed ?? 20261125))
const pick = <T>(xs: readonly T[]) => xs[Math.floor(random() * xs.length)]

type Profile = { name: string; range: number; skill: string; passive: string; stars: number }
const profiles = new Map<string, Profile>()
for (const name of Object.values(Pkm)) {
  try {
    const p = PokemonFactory.createPokemonFromName(name as Pkm)
    profiles.set(name, { name, range: p.range, skill: p.skill, passive: p.passive, stars: p.stars })
  } catch { /* unbuildable placeholder entries */ }
}
const fighters = [...profiles.values()].filter(p => p.name !== Pkm.DEFAULT && p.skill !== Ability.DEFAULT || p.passive)

const holdable = [...new Set<Item>([...ItemComponents, ...CraftableItems, ...Berries, ...SynergyStones, ...Tools, ...AtlasItems, ...WeatherRocks, ...ZCrystals, ...TeraShards, ...FossilStones])]
  .filter(i => !(TMs as readonly Item[]).includes(i))

// Melee in front, ranged behind, filling rows 3 → 1 (y=1 is the back row of the player's half).
function place(names: string[], items: (string[] | undefined)[] = []): Unit[] {
  const order = names.map((name, i) => ({ name, i, range: profiles.get(name)?.range ?? 1 }))
    .sort((a, b) => a.range - b.range || a.i - b.i)
  const cells: [number, number][] = []
  for (const y of [3, 2, 1]) for (const x of [3, 4, 2, 5, 1, 6, 0, 7]) cells.push([x, y])
  return order.slice(0, cells.length).map((u, k) => ({ id: "p" + u.i, name: u.name, x: cells[k][0], y: cells[k][1], items: items[u.i] ?? [] }))
}

function side(name: string, units: Unit[]): Side {
  return { name, units, items: [], level: units.length }
}

const cases: FightCase[] = []
let n = 0
const add = (kind: string, stage: number, blue: Side, red: Side, extra: Partial<FightCase> = {}) =>
  cases.push({ id: `${kind}-${String(n++).padStart(5, "0")}`, stage, seed: Math.floor(random() * 2 ** 31), blue, red,
    ...(n % 3 === 0 ? { tickMs: 16 } : {}), ...extra })

// 1. Unit coverage: each unit on a small board against a random board, with no items.
const perUnit = Number(args["per-unit"] ?? 1)
for (const unit of fighters) {
  for (let k = 0; k < perUnit; k++) {
    const allies = Array.from({ length: 3 }, () => pick(fighters).name)
    const enemies = Array.from({ length: 4 }, () => pick(fighters).name)
    add("unit", 10 + Math.floor(random() * 20), side("blue", place([unit.name, ...allies])), side("red", place(enemies)))
  }
}

// 2. Item coverage: each holdable item on a random carrier, against an itemized board.
const perItem = Number(args.items ?? 2)
for (const item of holdable) {
  for (let k = 0; k < perItem; k++) {
    const blueNames = Array.from({ length: 5 }, () => pick(fighters).name)
    const redNames = Array.from({ length: 5 }, () => pick(fighters).name)
    const blueItems = blueNames.map((_, i) => i === 0 ? [item] : random() < 0.4 ? [pick(holdable)] : [])
    const redItems = redNames.map(() => random() < 0.5 ? [pick(holdable), pick(holdable)].filter((x, i, xs) => xs.indexOf(x) === i) : [])
    add("item", 10 + Math.floor(random() * 25), side("blue", place(blueNames, blueItems)), side("red", place(redNames, redItems)))
  }
}

// 3. Real boards: finished ranked lineups paired against each other (synergies, full item builds).
const lineups: { units: { name: string; items: string[] }[] }[] = []
for (const file of ["ranked-finish-lineups.json", "recorded-ranked-winners-256.json", "fresh-ranked-elite-finishes.json"]) {
  try { lineups.push(...JSON.parse(readFileSync(join(root, "full-match", "benchmark", file), "utf8"))) } catch { /* optional */ }
}
const knownItems = new Set<string>(Object.values(Item))
const usableUnits = (units: { name: string; items: string[] }[]) =>
  units.filter(u => profiles.has(u.name)).map(u => ({ ...u, items: u.items.filter(i => knownItems.has(i)) }))
const usable = lineups.map(l => usableUnits(l.units)).filter(u => u.length >= 3)
const real = Math.min(Number(args.real ?? 400), usable.length * 4)
for (let k = 0; k < real && usable.length > 1; k++) {
  const a = pick(usable), b = pick(usable)
  add("real", 20 + Math.floor(random() * 15),
    side("blue", place(a.map(u => u.name), a.map(u => u.items))),
    side("red", place(b.map(u => u.name), b.map(u => u.items))))
}

// 3b. v7 boards scraped from public game histories (Mega/Tera/Z-crystal builds, v7 synergies).
{
  const file = args["v7-boards"] ?? join(root, "full-match", "benchmark", "v7-scraped-boards.json")
  let boards: { units: { name: string; items: string[] }[] }[] = []
  try { boards = JSON.parse(readFileSync(file, "utf8")) } catch { /* optional */ }
  const usable7 = boards.map(b => usableUnits(b.units)).filter(u => u.length >= 3)
  const real7 = Math.min(Number(args.real7 ?? 600), usable7.length * 4)
  for (let k = 0; k < real7 && usable7.length > 1; k++) {
    const a = pick(usable7), b = pick(usable7)
    add("real7", 20 + Math.floor(random() * 15),
      side("blue", place(a.map(u => u.name), a.map(u => u.items))),
      side("red", place(b.map(u => u.name), b.map(u => u.items))))
  }
}

// 4. Community bot boards at their scripted stages (early/mid game shapes, PvP rules).
try {
  const bots = JSON.parse(readFileSync(join(root, ".bot-cache.json"), "utf8")) as { steps: { board: { name: string; x: number; y: number; items?: string[] }[] }[] }[]
  const boards = bots.flatMap(b => b.steps.map((s, i) => ({ stage: i + 1, units: s.board.filter(u => profiles.has(u.name) && u.y > 0) })))
    .filter(b => b.units.length >= 2)
  for (let k = 0; k < Number(args.bots ?? 200) && boards.length > 1; k++) {
    const a = pick(boards), b = pick(boards)
    const toUnits = (us: typeof a.units) => us.map((u, i) => ({ id: "b" + i, name: u.name, x: u.x, y: u.y, items: (u.items ?? []).filter(i => knownItems.has(i)) }))
    add("bot", Math.max(a.stage, 2), side("blue", toUnits(a.units)), side("red", toUnits(b.units)))
  }
} catch { /* optional */ }

writeFileSync(out, cases.map(c => JSON.stringify(c)).join("\n") + "\n")
console.error(`wrote ${cases.length} cases (${fighters.length} units, ${holdable.length} items) to ${out}`)
