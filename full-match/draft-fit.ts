import { SetSchema } from "../.full-upstream/node_modules/@colyseus/schema"
import { ItemStats, SynergyTiersThresholds } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { computeSynergies } from "../.full-upstream/app/models/colyseus-models/synergies"
import type { IPokemon } from "../.full-upstream/app/types"
import { Ability } from "../.full-upstream/app/types/enum/Ability"
import { Stat } from "../.full-upstream/app/types/enum/Game"
import { Item, ItemComponents, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"

const sustain = new Set([
  Ability.PROTECT, Ability.RECOVER, Ability.BIDE, Ability.KING_SHIELD, Ability.IRON_DEFENSE,
  Ability.COTTON_GUARD, Ability.LUNAR_BLESSING, Ability.PSYSHIELD_BASH, Ability.SPIKY_SHIELD,
  Ability.SHIELDS_UP, Ability.STOCKPILE, Ability.SLACK_OFF
])
const support = new Set([
  Ability.LUNAR_BLESSING, Ability.HELPING_HAND, Ability.WISH, Ability.FOLLOW_ME, Ability.AFTER_YOU,
  Ability.SOFT_BOILED, Ability.TAILWIND, Ability.NUTRIENTS, Ability.COSMIC_POWER_MOON, Ability.PURIFY,
  Ability.COSMIC_POWER_SUN, Ability.PSYCHIC_SURGE, Ability.MISTY_SURGE, Ability.AQUA_RING,
  Ability.DARK_VOID, Ability.FAIRY_LOCK, Ability.DISARMING_VOICE, Ability.MOONGEIST_BEAM
])
const areaDamage = new Set([
  Ability.ORIGIN_PULSE, Ability.PRECIPICE_BLADES, Ability.THUNDER, Ability.MOONGEIST_BEAM,
  Ability.BLIZZARD, Ability.DRACO_METEOR, Ability.STEAM_ERUPTION, Ability.EXPLOSION, Ability.BOOMBURST,
  Ability.MIND_BLOWN, Ability.GLACIATE, Ability.CORE_ENFORCER, Ability.WILDBOLT_STORM,
  Ability.BLEAKWIND_STORM, Ability.SANDSEAR_STORM, Ability.SPRINGTIDE_STORM, Ability.PSYSTRIKE
])
const lowDamage = new Set([
  Ability.TELEPORT, Ability.PROTECT, Ability.NUTRIENTS, Ability.AQUA_RING, Ability.WISH,
  Ability.TAILWIND, Ability.FOLLOW_ME, Ability.AFTER_YOU, Ability.LUNAR_BLESSING, Ability.IRON_DEFENSE
])
const unscoredItems = new Set<Item>([...ItemComponents, ...UnholdableItems])
const alsoDefensive = new Set([Item.MAX_REVIVE, Item.SHINY_CHARM, Item.POKE_DOLL, Item.ROCKY_HELMET, Item.ASSAULT_VEST])
const alsoOffensive = new Set([Item.SOUL_DEW, Item.SCOPE_LENS, Item.SHELL_BELL, Item.WIDE_LENS, Item.RAZOR_FANG])

function itemRoles(item: Item) {
  const stats = ItemStats[item] ?? {}
  return {
    tank: (stats[Stat.HP] ?? 0) / 52 + ((stats[Stat.DEF] ?? 0) + (stats[Stat.SPE_DEF] ?? 0)) / 12 +
      (alsoDefensive.has(item) ? 1.8 : 0),
    damage: (stats[Stat.ATK] ?? 0) / 8 + (stats[Stat.AP] ?? 0) / 28 + (stats[Stat.PP] ?? 0) / 17 +
      (stats[Stat.SPEED] ?? 0) / 16 + (alsoOffensive.has(item) ? 1.6 : 0)
  }
}

export function roleProfile(unit: Pokemon) {
  const items = [...unit.items]
  const held = items.filter(item => !unscoredItems.has(item)).map(itemRoles)
  const tankItems = held.reduce((sum, item) => sum + item.tank, 0)
  const damageItems = held.reduce((sum, item) => sum + item.damage, 0)
  const guard = Math.min(unit.def, unit.speDef) + Math.max(unit.def, unit.speDef) * 0.42
  const spell = unit.skill
  const itemSlots = unit.canHoldItems ? Math.max(0, 3 - items.length) : 0
  return {
    unit,
    items,
    types: [...unit.types],
    base: unit.maxHP / 44 + unit.stars * 2.8 + unit.atk / 4 + guard / 13 + held.length * 1.15,
    tank: unit.maxHP * (1 + Math.min(44, guard) / 95) / 24 * (unit.range <= 1 ? 1 : 0.27) +
      (sustain.has(spell) ? 3.8 : 0) + tankItems * (unit.range <= 1 ? 1 : 0.4),
    damage: (unit.atk * (0.8 + unit.speed / 180) / 3.4 + (areaDamage.has(spell) ? 5.5 : 0) +
      (Math.min(4, unit.range) - 1) * 1.3 + damageItems) * (lowDamage.has(spell) ? 0.48 : 1),
    support: support.has(spell) ? 2.4 + Math.max(0, (105 - unit.maxPP) / 33) : 0,
    itemSlots
  }
}

type Profile = ReturnType<typeof roleProfile>
type Option = { index: number; units: readonly Pokemon[] }

function preview(unit: Profile): IPokemon {
  // The game adds item traits and rewrites Protean previews in place.
  return {
    name: unit.unit.name, index: unit.unit.index, passive: unit.unit.passive, positionY: 1,
    types: new SetSchema(unit.types), items: new SetSchema(unit.items)
  } as IPokemon
}

export function chooseRoleAwareDraft(player: Player, slots: number, options: readonly Option[], nextSlot = false) {
  if (options.length < 2 || slots < 2) return
  const owned = [...player.board.values()].filter(unit => unit.canBePlaced).map(roleProfile)
  const permanent = owned.filter(({ unit }) => unit.positionY > 0 && !unit.doesCountForTeamSize)
  const field = owned.filter(({ unit }) => unit.positionY > 0 && unit.doesCountForTeamSize)
  if (field.length > slots) return
  const bench = owned.filter(({ unit }) => unit.positionY === 0 && unit.doesCountForTeamSize)
    .sort((a, b) => b.base - a.base).slice(0, 5)
  const supply = [...player.items].filter(item => !unscoredItems.has(item)).map(itemRoles)
  const spareEquipment = [Math.max(0, ...supply.map(item => item.tank)), Math.max(0, ...supply.map(item => item.damage))]
  const score = (team: readonly Profile[]) => {
    const units = team.concat(permanent)
    const counts = computeSynergies(units.map(preview), player.bonusSynergies, player.specialGameRule)
    let traits = 0
    for (const [trait, count] of counts) {
      const level = SynergyTiersThresholds[trait].filter(n => count >= n).length
      const weight = trait === Synergy.BABY ? 1.5 : trait === Synergy.WATER ? 2.1 : 3.3
      traits += weight * level + (level > 1 ? (level - 1) * 1.2 : 0)
    }
    const tank = units.map(unit => unit.tank).sort((a, b) => b - a)
    const damage = units.map(unit => unit.damage).sort((a, b) => b - a)
    const utility = units.map(unit => unit.support).sort((a, b) => b - a)
    const frontline = (tank[0] ?? 0) * 0.92 + (tank[1] ?? 0) * 0.63
    const carries = (damage[0] ?? 0) * 0.92 + (damage[1] ?? 0) * 0.51
    const freeTank = units.some(unit => unit.itemSlots && unit.tank >= 8 && unit.unit.range <= 1)
    const freeCarry = units.some(unit => unit.itemSlots && unit.damage >= 8)
    return traits + frontline + carries + (utility[0] ?? 0) + (utility[1] ?? 0) * 0.63 +
      units.reduce((sum, unit) => sum + unit.base, 0) +
      (freeTank ? Math.min(spareEquipment[0], 5) * 0.65 : 0) +
      (freeCarry ? Math.min(spareEquipment[1], 5) * 0.65 : 0)
  }
  const makeBase = (cap: number) => {
    let result = field.slice()
    while (result.length < cap) {
      const additions = bench.filter(unit => !result.includes(unit))
        .map(unit => ({ unit, value: score([...result, unit]) })).sort((a, b) => b.value - a.value)
      if (!additions.length) break
      result.push(additions[0].unit)
    }
    // Count an improvement we already own as baseline, even if still on the bench.
    let best = { team: result, value: score(result) }
    for (const unit of bench.filter(unit => !result.includes(unit))) {
      for (const [i, outgoing] of result.entries()) {
        if (!outgoing.unit.canBeBenched) continue
        const team = result.map((existing, j) => i === j ? unit : existing)
        const value = score(team)
        if (value > best.value) best = { team, value }
      }
    }
    return best
  }
  const current = makeBase(slots)
  const future = nextSlot ? makeBase(slots + 1) : undefined

  const gain = (base: ReturnType<typeof makeBase>, draft: Profile[], cap: number) => {
    let best = base.value
    const test = (incoming: Profile[]) => {
      const replacements = Math.max(0, base.team.length + incoming.length - cap)
      const candidates = base.team.filter(profile => profile.unit.canBeBenched)
      const add = (removed: Profile[]) => {
        best = Math.max(best, score(base.team.filter(unit => !removed.includes(unit)).concat(incoming)))
      }
      if (!replacements) add([])
      else if (replacements === 1) candidates.forEach(removed => add([removed]))
      else if (replacements === 2) {
        candidates.forEach((first, i) => candidates.slice(i + 1).forEach(second => add([first, second])))
      }
    }
    draft.forEach(unit => test([unit]))
    if (draft.length === 2) test(draft)
    return best - base.value
  }
  const candidates = options.flatMap(option => {
    const draft = option.units.filter(unit => unit.canBePlaced && unit.doesCountForTeamSize).map(roleProfile)
    if (!draft.length || draft.length > 2) return []
    const currentGain = gain(current, draft, slots)
    const nextGain = future ? gain(future, draft, slots + 1) : currentGain
    return [{ index: option.index, value: currentGain * 0.8 + nextGain * 0.2 }]
  }).sort((a, b) => b.value - a.value || a.index - b.index)
  const [best, runnerUp] = candidates
  if (best && best.value > 0 && (!runnerUp || best.value - runnerUp.value > 0.25)) return best.index
}
