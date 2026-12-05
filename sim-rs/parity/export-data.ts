// Exports upstream static game data (units, enums, config tables) to sim-rs/data/*.json
// so the Rust engine reads exactly the numbers the pinned upstream revision uses.
//
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/export-data.ts
import { mkdirSync, readdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import PokemonFactory from "../../.upstream/app/models/pokemon-factory"
import { PokemonClasses } from "../../.upstream/app/models/colyseus-models/pokemon"
import { Pkm } from "../../.upstream/app/types/enum/Pokemon"

const upstream = join(__dirname, "..", "..", ".upstream", "app")
const outDir = join(__dirname, "..", "data")
mkdirSync(outDir, { recursive: true })

function plain(value: unknown, depth = 0): unknown {
  if (depth > 12) return undefined
  if (value === null || typeof value === "number" || typeof value === "string" || typeof value === "boolean") return value
  if (typeof value === "function" || typeof value === "symbol" || typeof value === "undefined") return undefined
  if (value instanceof Map) return { $map: [...value].map(([k, v]) => [plain(k, depth + 1), plain(v, depth + 1)]) }
  if (value instanceof Set) return [...value].map(v => plain(v, depth + 1))
  if (Array.isArray(value)) return value.map(v => plain(v, depth + 1))
  if (typeof value === "object") {
    const proto = Object.getPrototypeOf(value)
    if (proto !== Object.prototype && proto !== null) return undefined // class instances are behaviour, not data
    const out: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(value as object)) {
      const p = plain(v, depth + 1)
      if (p !== undefined) out[k] = p
    }
    return out
  }
  return undefined
}

function exportModules(dir: string, name: string) {
  const table: Record<string, Record<string, unknown>> = {}
  for (const file of readdirSync(join(upstream, dir)).filter(f => f.endsWith(".ts") && !f.endsWith(".test.ts"))) {
    // eslint-disable-next-line @typescript-eslint/no-require-imports
    const mod = require(join(upstream, dir, file))
    const exports: Record<string, unknown> = {}
    for (const [key, value] of Object.entries(mod)) {
      const p = plain(value)
      if (p !== undefined) exports[key] = p
    }
    table[file.replace(/\.ts$/, "")] = exports
  }
  writeFileSync(join(outDir, name), JSON.stringify(table))
  return Object.keys(table).length
}

const UNIT_FIELDS = ["name", "index", "rarity", "stars", "hp", "maxHP", "atk", "def", "speDef", "speed", "range", "maxPP", "ap", "luck",
  "critChance", "critPower", "skill", "passive", "evolution", "evolutions", "evolutionRule", "additional", "regional",
  "canHoldItems", "canBeBenched", "canBeSold", "stacks", "stacksRequired", "shiny", "emotion", "dodge"] as const

const units: Record<string, unknown>[] = []
const hooks: Record<string, string[]> = {}
for (const name of Object.values(Pkm)) {
  let p
  try { p = PokemonFactory.createPokemonFromName(name as Pkm) } catch { continue }
  const row: Record<string, unknown> = {}
  for (const f of UNIT_FIELDS) row[f] = plain((p as any)[f])
  row.types = [...p.types]
  row.evolutions = [...p.evolutions]
  units.push(row)
  // Record which per-class behaviour hooks a unit overrides (these are ported by hand).
  const cls = PokemonClasses[name as Pkm]
  if (cls) {
    const own = Object.getOwnPropertyNames(cls.prototype).filter(k => k !== "constructor")
    if (own.length) hooks[name] = own
  }
}
writeFileSync(join(outDir, "units.json"), JSON.stringify(units))
writeFileSync(join(outDir, "unit-hooks.json"), JSON.stringify(hooks, null, 1))
const enums = exportModules("types/enum", "enums.json")
const config = exportModules("config/game", "config.json")
console.error(`exported ${units.length} units, ${Object.keys(hooks).length} with hooks, ${enums} enum modules, ${config} config modules`)

// ---- engine tables used by the Rust core (abilities flags, effect wiring, sprite timings, precomputed data)
/* eslint-disable @typescript-eslint/no-require-imports */
{
  const { AbilityStrategies } = require(join(upstream, "core/abilities/abilities"))
  const abilities: Record<string, { cls: string; requiresTarget: boolean; canCritByDefault: boolean }> = {}
  for (const [k, s] of Object.entries<any>(AbilityStrategies)) {
    abilities[k] = { cls: s.constructor.name, requiresTarget: s.requiresTarget, canCritByDefault: s.canCritByDefault }
  }
  writeFileSync(join(outDir, "abilities.json"), JSON.stringify(abilities, null, 0))

  const E = require(join(upstream, "core/effects/effect"))
  const { ItemEffects } = require(join(upstream, "core/effects/items"))
  const { PassiveEffects } = require(join(upstream, "core/effects/passives"))
  const { DishEffects } = require(join(upstream, "core/effects/dishes"))
  const bases = Object.keys(E).filter(k => typeof E[k] === "function" && (E[k] === E.Effect || E[k].prototype instanceof E.Effect))
  const chain = (o: any) => { const out: string[] = []; let p = Object.getPrototypeOf(o); while (p && p.constructor !== Object) { out.push(p.constructor.name); p = Object.getPrototypeOf(p) } return out }
  const desc = (e: any) => {
    const isFn = typeof e === "function" && !(e.prototype instanceof E.Effect)
    const inst = isFn ? e() : e
    return { fn: isFn, cls: inst.constructor.name, base: chain(inst).find(n => bases.includes(n) && n !== "Effect") ?? "Effect",
      priority: inst.priority, origin: inst.origin ?? null, intervalMs: inst.intervalMs ?? null }
  }
  const dump = (t: any) => Object.fromEntries(Object.entries<any>(t).map(([k, v]) => [k, (v ?? []).map(desc)]))
  writeFileSync(join(outDir, "effect-index.json"), JSON.stringify({ items: dump(ItemEffects), passives: dump(PassiveEffects), dishes: dump(DishEffects) }))

  writeFileSync(join(outDir, "delays.json"), JSON.stringify(require(join(upstream, "types/delays.json"))))
  const { PRECOMPUTED_POKEMONS_PER_TYPE } = require(join(upstream, "models/precomputed/precomputed-types"))
  const { getPokemonData } = require(join(upstream, "models/precomputed/precomputed-pokemon-data"))
  const { PRECOMPUTED_POKEMONS_PER_RARITY } = require(join(upstream, "models/precomputed/precomputed-rarity"))
  const { PRECOMPUTED_POKEMONS_PER_TYPE_AND_CATEGORY } = require(join(upstream, "models/precomputed/precomputed-types-and-categories"))
  const data: Record<string, unknown> = {}
  for (const name of Object.values(Pkm)) data[name as string] = plain(getPokemonData(name as Pkm))
  writeFileSync(join(outDir, "precomputed.json"), JSON.stringify({ pokemonsPerType: PRECOMPUTED_POKEMONS_PER_TYPE, pokemonsPerRarity: PRECOMPUTED_POKEMONS_PER_RARITY, pokemonsPerTypeAndCategory: PRECOMPUTED_POKEMONS_PER_TYPE_AND_CATEGORY, pokemonData: data }))
  console.error(`exported ${Object.keys(abilities).length} ability strategies, effect index, delays, precomputed data`)
}
