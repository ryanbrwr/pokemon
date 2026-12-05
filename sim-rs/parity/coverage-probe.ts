// Runtime coverage probes for the pinned upstream combat code (upstream files stay untouched).
//
// Importing this module wraps ability strategies, effect registries (items, passives, dishes,
// synergies), effect classes, Status.trigger*, Simulation.applyEffect and a few playerState
// consumers. probeCase(fc) runs a FightCase through oracle.runCase and returns the set of
// feature keys that fired. universe() lists every feature key that could fire, by category.
//
// Feature keys are "<category>:<name>". Categories:
//   ability       an AbilityStrategy.process call (abilityRed: cast by a red-team unit)
//   tm            a Human unit holding a TM cast the TM ability
//   item          a held item on a unit still alive 3 s into the fight
//   itemEffect    an effect from ItemEffects[item] applied (combat-time effect classes only);
//                 itemEffectPart/passiveEffectPart/dishEffectPart: the i-th effect of that entry
//   playerItem    an item in side.items (weather rocks, wands, cell battery) with a fight >= 3 s
//   tier          a synergy tier effect active for a team ("tier:blue:BLAZE")
//   applyEffect   Simulation.applyEffect switch case reached
//   effectClass   apply() of an effect class (synergy/item/passive classes)
//   status        Status.trigger* call
//   passive       a unit with that passive alive 3 s into the fight
//   passiveEffect an effect from PassiveEffects[passive] applied
//   dish          a dish consumed at fight start
//   dishEffect    an effect from DishEffects[dish] applied
//   weather, rule, pve, mode, playerState
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { runCase, type FightCase, type Trace } from "./oracle"
import Simulation from "../../.upstream/app/core/simulation"
import { Team } from "../../.upstream/app/types/enum/Game"
import Status from "../../.upstream/app/models/colyseus-models/status"
import { AbilityStrategies } from "../../.upstream/app/core/abilities/abilities"
import { Ability } from "../../.upstream/app/types/enum/Ability"
import { Item, TMs, AbilityPerTM, UnholdableItems, WeatherRocks, Wands, Dishes, WeatherByWeatherRocks } from "../../.upstream/app/types/enum/Item"
import { Passive } from "../../.upstream/app/types/enum/Passive"
import { Weather } from "../../.upstream/app/types/enum/Weather"
import { SpecialGameRule } from "../../.upstream/app/types/enum/SpecialGameRule"
import { SynergyTiers } from "../../.upstream/app/config"
import { PVEStages } from "../../.upstream/app/models/pve-stages"
import * as EffectBase from "../../.upstream/app/core/effects/effect"
import * as ItemsModule from "../../.upstream/app/core/effects/items"
import * as PassivesModule from "../../.upstream/app/core/effects/passives"
import * as SynergiesModule from "../../.upstream/app/core/effects/synergies"
import * as DishesModule from "../../.upstream/app/core/effects/dishes"
import * as Acceleration from "../../.upstream/app/core/effects/passives/acceleration"
import * as Bergmite from "../../.upstream/app/core/effects/passives/bergmite-on-back"
import * as Falinks from "../../.upstream/app/core/effects/passives/falinks-formation"

const upstream = join(__dirname, "..", "..", ".upstream", "app")
const { Effect } = EffectBase as any
const { ItemEffects } = ItemsModule as any
const { PassiveEffects } = PassivesModule as any
const { SynergyEffects } = SynergiesModule as any
const { DishEffects } = DishesModule as any

let current: Set<string> | null = null
const hit = (key: string) => { current?.add(key) }

// Effect classes that never run inside a fight (shop/pick-phase hooks).
const NON_COMBAT = ["OnStageStartEffect", "OnItemDroppedEffect", "OnChangePositionEffect", "OnEvolutionEffect",
  "OnSpotlightChangeEffect", "OnGroundDiggingEffect", "OnItemUnequippedEffect"].map(n => (EffectBase as any)[n]).filter(Boolean)
const isCombat = (e: any) => !NON_COMBAT.some(C => e instanceof C)

// ---------- abilities ----------
for (const [skill, strategy] of Object.entries(AbilityStrategies)) {
  const process = strategy.process
  strategy.process = function (this: unknown, pokemon: any, ...rest: unknown[]) {
    hit("ability:" + skill)
    if (pokemon?.team === Team.RED_TEAM) hit("abilityRed:" + skill)
    if (current && pokemon?.tm && pokemon.tm === skill) hit("tm:" + skill)
    return (process as any).call(this, pokemon, ...rest)
  } as typeof process
}

// ---------- effect classes ----------
const classNames = new Map<Function, string>()
const effectModules: [string, any][] = [["base", EffectBase], ["items", ItemsModule], ["passives", PassivesModule],
  ["synergies", SynergiesModule], ["dishes", DishesModule], ["passives", Acceleration], ["passives", Bergmite], ["passives", Falinks]]
const classOrigin = new Map<string, string>() // class name -> module
for (const [mod, ns] of effectModules) {
  for (const [name, value] of Object.entries(ns)) {
    if (typeof value === "function" && (value === Effect || value.prototype instanceof Effect)) {
      classNames.set(value, name)
      if (mod !== "base") classOrigin.set(name, mod)
    }
  }
}
const keyOfInstance = (self: any) => "effectClass:" + (classNames.get(self?.constructor) ?? self?.constructor?.name ?? "?")
const wrapFn = (fn: Function, key: () => string) => function (this: any, ...args: any[]) {
  hit(key.call(this))
  return fn.apply(this, args)
}
for (const cls of classNames.keys()) {
  const proto = cls.prototype
  const own = Object.getOwnPropertyDescriptor(proto, "apply")
  if (!own || typeof own.value !== "function") continue
  const original = own.value
  const wrapped = function (this: any, ...args: any[]) { hit(keyOfInstance(this)); return original.apply(this, args) }
  Object.defineProperty(proto, "apply", {
    configurable: true,
    get() { return wrapped },
    set(this: any, fn: Function) {
      const self = this
      Object.defineProperty(this, "apply", { configurable: true, writable: true, enumerable: true,
        value: wrapFn(fn, () => keyOfInstance(self)) })
    }
  })
}
// Instances built at module load already own an apply: wrap them too (keyed by class).
const wrappedInstances = new WeakSet<object>()
function wrapInstanceClass(e: any) {
  if (!e || wrappedInstances.has(e)) return
  wrappedInstances.add(e)
  if (Object.prototype.hasOwnProperty.call(e, "apply")) {
    const fn = e.apply
    Object.defineProperty(e, "apply", { configurable: true, writable: true, enumerable: true, value: wrapFn(fn, () => keyOfInstance(e)) })
  }
}

// ---------- registries (attribution to item / passive / dish / synergy) ----------
function ownerEntity(args: any[]): any {
  const a = args[0]
  if (!a) return null
  if (a.items && a.types && "passive" in a) return a
  for (const k of ["entity", "pokemon", "attacker"]) if (a[k]?.items && "passive" in a[k]) return a[k]
  return null
}
type Registry = { kind: string; table: Record<string, any[]>; owns: (entity: any, key: string) => boolean }
const registries: Registry[] = [
  { kind: "itemEffect", table: ItemEffects, owns: (e, k) => e.items?.has?.(k) },
  { kind: "passiveEffect", table: PassiveEffects, owns: (e, k) => e.passive === k },
  { kind: "dishEffect", table: DishEffects, owns: () => true },
  { kind: "synergyEffect", table: SynergyEffects, owns: (e, k) => true }
]
const registryUniverse: Record<string, Set<string>> = {}
const registryParts: Record<string, Set<string>> = {} // "<key>#<index in the registry list>"
const registryNonCombat: Record<string, Set<string>> = {}
for (const reg of registries) {
  const combatKeys = new Set<string>(); const nonCombatKeys = new Set<string>(); const parts = new Set<string>()
  registryUniverse[reg.kind] = combatKeys; registryNonCombat[reg.kind] = nonCombatKeys; registryParts[reg.kind] = parts
  type Cand = [key: string, index: number]
  const owners = new Map<object, Cand[]>()
  for (const [key, list] of Object.entries(reg.table)) (list ?? []).forEach((e: any, i: number) => {
    if (Object.getPrototypeOf(e) === Function.prototype) return
    owners.set(e, [...(owners.get(e) ?? []), [key, i]])
  })
  const attribute = (candidates: Cand[], args: any[]) => {
    let chosen = candidates
    if (candidates.length > 1) {
      const owner = ownerEntity(args)
      const mine = owner ? candidates.filter(([k]) => reg.owns(owner, k)) : []
      if (mine.length) chosen = mine
    }
    for (const [k, i] of chosen) { hit(reg.kind + ":" + k); hit(reg.kind + "Part:" + k + "#" + i) }
  }
  for (const [key, list] of Object.entries(reg.table)) {
    (list ?? []).forEach((e: any, i: number) => {
      if (Object.getPrototypeOf(e) === Function.prototype) {
        const factory = e
        const sample = factory()
        if (isCombat(sample)) { combatKeys.add(key); parts.add(key + "#" + i) } else nonCombatKeys.add(key)
        list[i] = function () {
          const inst = factory()
          const fn = inst.apply
          Object.defineProperty(inst, "apply", { configurable: true, writable: true, enumerable: true,
            value: function (this: any, ...args: any[]) { attribute([[key, i]], args); return fn.apply(this, args) } })
          return inst
        }
      } else {
        if (isCombat(e)) { combatKeys.add(key); parts.add(key + "#" + i) } else nonCombatKeys.add(key)
        if ((e as any).__registryWrapped) return
        wrapInstanceClass(e)
        Object.defineProperty(e, "__registryWrapped", { value: true })
        const fn = e.apply
        const candidates = owners.get(e) ?? [[key, i]]
        Object.defineProperty(e, "apply", { configurable: true, writable: true, enumerable: true,
          value: function (this: any, ...args: any[]) { attribute(candidates, args); return fn.apply(this, args) } })
      }
    })
  }
  for (const k of combatKeys) nonCombatKeys.delete(k)
}
// Other module-level effect instances (e.g. electricTripleAttackEffect, humanHealEffect).
const instanceNames = new Map<object, string>()
for (const [, ns] of effectModules) for (const [name, value] of Object.entries(ns)) {
  if (value instanceof Effect && !(value as any).__registryWrapped) {
    instanceNames.set(value as object, name)
    const fn = (value as any).apply
    Object.defineProperty(value, "apply", { configurable: true, writable: true, enumerable: true,
      value: function (this: any, ...args: any[]) { hit("effectInstance:" + name); return fn.apply(this, args) } })
  }
}

// ---------- status ----------
const statusTriggers = Object.getOwnPropertyNames(Status.prototype).filter(n => /^trigger[A-Z]/.test(n) && typeof (Status.prototype as any)[n] === "function")
for (const name of statusTriggers) {
  const original = (Status.prototype as any)[name]
  ;(Status.prototype as any)[name] = function (this: any, ...args: any[]) { hit("status:" + name); return original.apply(this, args) }
}

// ---------- simulation ----------
const applyEffectSource = (() => {
  const src = readFileSync(join(upstream, "core", "simulation.ts"), "utf8")
  const start = src.indexOf("  applyEffect(pokemon")
  const end = src.indexOf("\n  update(dt", start)
  return src.slice(start, end)
})()
const applyEffectCases = [...new Set([...applyEffectSource.matchAll(/case EffectEnum\.(\w+)/g)].map(m => m[1]))]
const sim: any = Simulation.prototype
const applyEffect = sim.applyEffect
sim.applyEffect = function (this: any, pokemon: any, effect: string) { hit("applyEffect:" + effect); return applyEffect.call(this, pokemon, effect) }
const applyDish = sim.applyDishEffects
sim.applyDishEffects = function (this: any, dish: string, ...rest: any[]) { hit("dish:" + dish); return applyDish.call(this, dish, ...rest) }
const addPokemon = sim.addPokemon
sim.addPokemon = function (this: any, pokemon: any, x: number, y: number, team: number, isSpawn = false, ...rest: any[]) {
  if (isSpawn && current) {
    for (const p of [this.bluePlayer, this.redPlayer]) if (p?.flowerPots?.includes?.(pokemon)) hit("playerState:flowerPotSpawn")
  }
  return addPokemon.call(this, pokemon, x, y, team, isSpawn, ...rest)
}
const start = sim.start
sim.start = function (this: any, ...args: any[]) {
  this.__startPassives = new Set<string>()
  for (const team of [this.blueTeam, this.redTeam]) team.forEach((p: any) => { if (p.passive) this.__startPassives.add(p.passive) })
  for (const [team, set] of [["blue", this.blueEffects], ["red", this.redEffects]] as const) set?.forEach((e: string) => hit(`tier:${team}:${e}`))
  return start.apply(this, args)
}
const HELD_AFTER_MS = 3000
const update = sim.update
sim.update = function (this: any, dt: number) {
  const before = this.__elapsed ?? 0
  this.__elapsed = before + dt
  if (current && before < HELD_AFTER_MS && this.__elapsed >= HELD_AFTER_MS) {
    for (const team of [this.blueTeam, this.redTeam]) team.forEach((p: any) => {
      if (p.hp <= 0) return
      p.items.forEach((item: string) => hit("item:" + item))
      if (p.passive) hit("passive:" + p.passive)
    })
    this.__startPassives?.forEach((p: string) => hit("passive:" + p))
    // Player-level items count only where upstream reads them: rocks in their own weather,
    // wands with a Fairy tier, cell batteries with an Electric tier.
    for (const player of [this.bluePlayer, this.redPlayer]) {
      if (!player) continue
      const effects: Set<string> = player === this.bluePlayer ? this.blueEffects : this.redEffects
      const hasTier = (syn: string) => (SynergyTiers as any)[syn].some((e: string) => effects?.has(e))
      player.items?.forEach((item: string) => {
        const rockWeather = WeatherByWeatherRocks.get(item as any)
        if (rockWeather && rockWeather !== this.weather) return
        if ((Wands as string[]).includes(item) && !hasTier("FAIRY")) return
        if (item === Item.CELL_BATTERY && !hasTier("ELECTRIC")) return
        hit("playerItem:" + item)
      })
    }
  }
  return update.call(this, dt)
}

// ---------- universe ----------
// Every effect subclass declared in the effect modules (exported or not), found in the sources.
const baseNames = new Set(Object.keys(EffectBase))
const effectSubclasses = (() => {
  const dir = join(upstream, "core", "effects")
  const files = ["items.ts", "passives.ts", "synergies.ts", "dishes.ts", "passives/acceleration.ts", "passives/bergmite-on-back.ts", "passives/falinks-formation.ts"]
  const names = new Set<string>()
  for (const f of files) for (const m of readFileSync(join(dir, f), "utf8").matchAll(/class (\w+) extends (\w+)/g)) {
    const nonCombat = NON_COMBAT.some(C => classNames.get(C) === m[2])
    if (!baseNames.has(m[1]) && !nonCombat) names.add(m[1])
  }
  return [...names]
})()
const playerItemsRead = [...WeatherRocks, ...Wands, Item.CELL_BATTERY] as string[]
export const holdableItems = (Object.values(Item) as string[]).filter(i => !(UnholdableItems as string[]).includes(i))

export function universe(): Record<string, string[]> {
  const tiers = Object.values(SynergyTiers).flat() as string[]
  return {
    ability: Object.keys(AbilityStrategies).filter(a => a !== Ability.DEFAULT).map(a => "ability:" + a),
    abilityRed: Object.keys(AbilityStrategies).filter(a => a !== Ability.DEFAULT).map(a => "abilityRed:" + a),
    tm: TMs.map(t => "tm:" + AbilityPerTM[t]),
    item: holdableItems.map(i => "item:" + i),
    itemEffect: [...registryUniverse.itemEffect].map(i => "itemEffect:" + i),
    itemEffectPart: [...registryParts.itemEffect].map(i => "itemEffectPart:" + i),
    playerItem: playerItemsRead.map(i => "playerItem:" + i),
    tier: ["blue", "red"].flatMap(t => tiers.map(e => `tier:${t}:${e}`)),
    applyEffect: applyEffectCases.map(e => "applyEffect:" + e),
    effectClass: effectSubclasses.map(n => "effectClass:" + n),
    effectInstance: [...instanceNames.values()].map(n => "effectInstance:" + n),
    status: statusTriggers.map(s => "status:" + s),
    passive: (Object.values(Passive) as string[]).filter(p => p).map(p => "passive:" + p),
    passiveEffect: [...registryUniverse.passiveEffect].map(p => "passiveEffect:" + p),
    passiveEffectPart: [...registryParts.passiveEffect].map(p => "passiveEffectPart:" + p),
    dish: (Dishes as string[]).map(d => "dish:" + d),
    dishEffect: [...registryUniverse.dishEffect].map(d => "dishEffect:" + d),
    dishEffectPart: [...registryParts.dishEffect].map(d => "dishEffectPart:" + d),
    weather: (Object.values(Weather) as string[]).map(w => "weather:" + w),
    rule: (Object.values(SpecialGameRule) as string[]).map(r => "rule:" + r),
    pve: [...new Set(Object.values(PVEStages).map(s => s.name))].map(n => "pve:" + n),
    mode: ["mode:ghost", "mode:tick16", "mode:tick25", "mode:pve"],
    playerState: ["playerState:groundHoles", "playerState:groundHolesFullRows", "playerState:zygardeCells", "playerState:flowerPotSpawn",
      "playerState:moneyGholdengo", "playerState:lifeTimeTravel", "playerState:moneyPickup", ...ATLAS_COMBAT_NODES.map(n => "playerState:atlas:" + n)]
  }
}
// v7 Atlas nodes that combat code reads (simulation.ts ATLAS EFFECTS, pokemon-state ludicolo, LOOPLET item).
export const ATLAS_COMBAT_NODES = ["ampharos", "azurill", "bidoof", "loudred", "ludicolo",
  "looplet_pink_buff", "looplet_red_buff", "looplet_gold_buff", "looplet_green_buff", "looplet_blue_buff"]
export const nonCombatRegistry = () => Object.fromEntries(Object.entries(registryNonCombat).map(([k, v]) => [k, [...v]]))

// ---------- run ----------
export function probeCase(fc: FightCase, recordFrames = false): { trace: Trace; features: Set<string> } {
  const features = new Set<string>()
  current = features
  let trace: Trace
  try { trace = runCase(fc, undefined, recordFrames) } finally { current = null }
  if (trace.error) return { trace, features: new Set() }
  const spawnedPot = features.delete("playerState:flowerPotSpawn")
  features.add("weather:" + trace.weather)
  if (fc.rule) features.add("rule:" + fc.rule)
  if (fc.pve) { features.add("mode:pve"); const s = PVEStages[fc.stage]; if (s) features.add("pve:" + s.name) }
  if (fc.ghost) features.add("mode:ghost")
  features.add((fc.tickMs ?? 25) === 16 ? "mode:tick16" : "mode:tick25")
  for (const side of [fc.blue, fc.red] as any[]) {
    const ps = side?.playerState
    if (!ps) continue
    const holes: number[] = ps.groundHoles ?? []
    if (holes.some(h => h > 0) && features.has("effectClass:GroundHoleEffect")) features.add("playerState:groundHoles")
    if (holes.length >= 24 && holes.every(h => h === 5) && [...features].some(f => /^tier:\w+:DEEP_MINER$/.test(f)) && features.has("effectClass:GroundHoleEffect")) features.add("playerState:groundHolesFullRows")
    if (ps.flowerPots?.length && spawnedPot) features.add("playerState:flowerPotSpawn")
    if (holes.some(h => h === 5) && features.has("effectClass:ZygardeCellsEffect")) features.add("playerState:zygardeCells")
    if (ps.money !== undefined && ps.money >= (ps.maxInterest ?? 5) * 10 && side.units.some((u: any) => u.passive === Passive.GHOLDENGO || u.name?.startsWith("GHOLDENGO")) && features.has("passiveEffect:" + Passive.GHOLDENGO)) features.add("playerState:moneyGholdengo")
    if (ps.life !== undefined && ps.life < 100 && features.has("ability:" + Ability.TIME_TRAVEL)) features.add("playerState:lifeTimeTravel")
    if (ps.money !== undefined && ps.money > 0 && features.has("ability:" + Ability.PICKUP)) features.add("playerState:moneyPickup")
    for (const node of ps.atlasUnlockedNodes ?? []) {
      if (!ATLAS_COMBAT_NODES.includes(node) || trace.ticks < 120) continue
      if (node.startsWith("looplet_") && !side.units.some((u: any) => u.y > 0 && u.items?.includes("LOOPLET"))) continue
      features.add("playerState:atlas:" + node)
    }
  }
  return { trace, features }
}
