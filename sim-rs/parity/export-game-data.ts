// Exports the upstream game-side tables (everything around combat) to sim-rs/data/game.json,
// read by src/game/data.rs (`game::data::game_data()`). Owner: game batch `shop`.
// Pure functions of static data are exported as tables instead of being ported
// (getPokemonData, getPokemonBaseline, isInRegion per (Pkm, map), precomputed lists, shop lists).
//
// Usage (from the lab root):
//   .full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json sim-rs/parity/export-game-data.ts
// Deterministic: running it twice produces byte-identical output.
/* eslint-disable @typescript-eslint/no-require-imports */
import { existsSync, readdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"

const upstream = [join(__dirname, "..", "..", ".upstream", "app"), join(__dirname, "..", "..", "..", ".upstream", "app")].find(existsSync)!
const outFile = join(__dirname, "..", "data", "game.json")
const req = (p: string) => require(join(upstream, p))

function plain(value: unknown, depth = 0): unknown {
  if (depth > 14) return undefined
  if (value === null || typeof value === "string" || typeof value === "boolean") return value
  if (typeof value === "number") return Number.isFinite(value) ? (Object.is(value, -0) ? 0 : value) : String(value)
  if (typeof value === "function" || typeof value === "symbol" || typeof value === "undefined") return undefined
  if (value instanceof Map) return Object.fromEntries([...value].map(([k, v]) => [String(k), plain(v, depth + 1)]))
  if (value instanceof Set) return [...value].map(v => plain(v, depth + 1))
  if (Array.isArray(value)) return value.map(v => plain(v, depth + 1) ?? null)
  if (typeof value === "object") {
    const proto = Object.getPrototypeOf(value)
    if (proto !== Object.prototype && proto !== null) return undefined
    const out: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(value as object)) {
      const p = plain(v, depth + 1)
      if (p !== undefined) out[k] = p
    }
    return out
  }
  return undefined
}

const { Pkm, PkmFamily, PkmIndex, PkmDuos, PkmRegionalVariants, PkmRegionalBaseVariants, PkmByIndex, Unowns } = req("types/enum/Pokemon")
const { DungeonPMDO } = req("types/enum/Dungeon")
const { Rarity } = req("types/enum/Game")
const { PokemonClasses } = req("models/colyseus-models/pokemon")
const { getPokemonBaseline } = req("models/pokemon-factory")
const pd = req("models/precomputed/precomputed-pokemon-data")
const { PRECOMPUTED_POKEMONS_PER_RARITY } = req("models/precomputed/precomputed-rarity")
const { PRECOMPUTED_POKEMONS_PER_TYPE } = req("models/precomputed/precomputed-types")
const { RegionDetails } = req("config/maps/regions")
const { getBaseAltForm } = req("config/game/pokemons")
const { getUnitPowerScore } = req("core/bot-logic")
const { PVEStages } = req("models/pve-stages")

// ---- every plain export of config/game/*.ts (+ RegionDetails), flattened by upstream name
const config: Record<string, unknown> = {}
for (const file of readdirSync(join(upstream, "config/game")).filter(f => f.endsWith(".ts") && !f.endsWith(".test.ts")).sort()) {
  const mod = req(join("config/game", file))
  for (const [k, v] of Object.entries(mod)) {
    const p = plain(v)
    if (p !== undefined) config[k] = p
  }
}
config.RegionDetails = plain(RegionDetails)
for (const key of ["RemovableItems","SynergyItems","ItemRecipe","SynergyFlavors","SynergyGivenByGem","DishesGoingToInventory"]) {
  config[key] = plain(req("types/enum/Item")[key])
}
config.DungeonMaps = Object.values(DungeonPMDO)
config.NonPkm = req("types/enum/Pokemon").NonPkm
config.FlowerPotMons = req("core/flower-pots").FlowerPotMons
const C = (name: string) => req("config")[name]

// ---- getPokemonData for every Pkm (null = not in PRECOMPUTED_POKEMONS_DATA -> upstream fallback)
const pkms: string[] = Object.values(Pkm)
const pokemons: Record<string, unknown> = {}
for (const name of pkms) {
  const inData = name in pd.PRECOMPUTED_POKEMONS_DATA
  const d = pd.getPokemonData(name)
  const model = PokemonClasses[name] ? new PokemonClasses[name](name) : undefined
  pokemons[name] = {
    found: inData,
    powerScore: getUnitPowerScore(name),
    itemsTriggeringEvolution: model?.evolutionRule?.itemsTriggeringEvolution ?? [],
    canBeBenched: model?.canBeBenched ?? true,
    canBeSold: model?.canBeSold ?? true,
    index: d.index,
    skill: d.skill, passive: d.passive, stars: d.stars, rarity: d.rarity, additional: d.additional, regional: d.regional,
    hp: d.hp, pp: d.pp, range: d.range, types: [...d.types], evolution: d.evolution ?? null, evolutions: [...(d.evolutions ?? [])],
    stages: d.stages,
    family: PkmFamily[name] ?? null,
    baseline: getPokemonBaseline(name),
    baseAltForm: getBaseAltForm(name)
  }
}

// ---- isInRegion(map, state) truth table for every Pkm x (DungeonPMDO + "town").
// Evaluated without state, and with a state whose additionalPokemons.includes(x) answers
// true / false (recording x). Values: true, false, null (undefined), "throw".
const maps: string[] = [...Object.values(DungeonPMDO) as string[], "town"]
function evalRegion(pkm: string, map: string, mode: "none" | "yes" | "no", asked: Set<string>): unknown {
  const state = mode === "none" ? undefined : { additionalPokemons: { includes: (x: string) => { asked.add(x); return mode === "yes" } } }
  try {
    const r = new PokemonClasses[pkm](pkm).isInRegion(map, state)
    return r === undefined ? null : r
  } catch {
    return "throw"
  }
}
const isInRegion: Record<string, unknown> = {}
let multiAsk = 0
for (const pkm of pkms) {
  if (!PokemonClasses[pkm]) continue
  const asked = new Set<string>()
  const tables: Record<string, Record<string, unknown>> = { none: {}, yes: {}, no: {} }
  for (const mode of ["none", "yes", "no"] as const) {
    for (const map of maps) {
      const v = evalRegion(pkm, map, mode, asked)
      if (v !== false) tables[mode][map] = v // only non-false entries are stored
    }
  }
  if (asked.size > 1) multiAsk++
  const same = JSON.stringify(tables.yes) === JSON.stringify(tables.no)
  const row: Record<string, unknown> = { none: tables.none }
  if (asked.size > 0 && !same) {
    row.asks = [...asked]
    row.yes = tables.yes
    row.no = tables.no
  } else if (JSON.stringify(tables.yes) !== JSON.stringify(tables.none)) {
    row.yes = tables.yes // state given but not asked about anything (rare): same table both ways
    row.no = tables.yes
  }
  if (Object.keys(tables.none).length || row.yes) isInRegion[pkm] = row
}
for (const row of Object.values<any>(isInRegion)) for (const t of [row.none, row.yes, row.no]) for (const v of Object.values(t ?? {}))
  if (v !== true) throw new Error("isInRegion returned a non-boolean (undefined or a throw): data.rs assumes booleans, extend it")
if (multiAsk) throw new Error(`isInRegion asks about more than one additional pokemon for ${multiAsk} classes`)

// ---- precomputed lists
const tier1 = (f: (l: string[]) => string[]) => Object.fromEntries(Object.keys(Rarity).map(r => [r, f(PRECOMPUTED_POKEMONS_PER_RARITY[r] ?? [])]))
const shopLists = Object.fromEntries(["COMMON", "UNCOMMON", "RARE", "EPIC", "ULTRA"].map(r => [r, pd.getRegularsTier1(PRECOMPUTED_POKEMONS_PER_RARITY[r])]))

const stageDuration: Record<string, number> = {}
for (const [k, v] of Object.entries<number>(C("StageDuration"))) stageDuration[k === "DEFAULT" ? "-1" : k] = v

const out = {
  format: "pac-game-data/1",
  stageDuration,
  expTable: C("ExpTable"),
  itemCarouselStages: C("ItemCarouselStages"),
  portalCarouselStages: C("PortalCarouselStages"),
  additionalPicksStages: C("AdditionalPicksStages"),
  shopLists,
  poolSize: C("PoolSize"),
  rarityProbabilityPerLevel: C("RarityProbabilityPerLevel"),
  config,
  pokemons,
  isInRegion,
  pkmDuos: PkmDuos,
  pkmRegionalVariants: PkmRegionalVariants,
  pkmIndex: PkmIndex,
  pkmByIndex: PkmByIndex,
  pkmRegionalBaseVariants: PkmRegionalBaseVariants,
  unowns: Unowns,
  itemComponentsNoFossilOrScarf: req("types/enum/Item").ItemComponentsNoFossilOrScarf,
  precomputed: {
    pokemonsPerRarity: PRECOMPUTED_POKEMONS_PER_RARITY,
    pokemonsPerType: PRECOMPUTED_POKEMONS_PER_TYPE,
    regionalMons: pd.PRECOMPUTED_REGIONAL_MONS,
    regularsTier1: tier1(pd.getRegularsTier1),
    additionalsTier1: tier1(pd.getAdditionalsTier1)
  },
  pveStages: plain(PVEStages)
}
writeFileSync(outFile, JSON.stringify(out))
console.error(`game.json: ${pkms.length} pkm, ${Object.keys(isInRegion).length} with isInRegion entries, ${Object.keys(config).length} config constants, ${maps.length} maps`)
