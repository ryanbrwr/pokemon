import { ItemStats, SynergyTiersThresholds } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { OnDragDropCombineCommand } from "../.full-upstream/app/rooms/commands/game-commands"
import { Stat } from "../.full-upstream/app/types/enum/Game"
import { Item, ItemComponents, ItemRecipe, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"
import type { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import type { TrainingRoom } from "./room"
import { chooseCombatCraft } from "./combat-craft"
import measured from "./benchmark/item-effects.json"
import measuredSecond from "./benchmark/item-effects-2.json"

type Recipe = { result: Item; parts: [Item, Item] }
type Holder = { unit: Pokemon; items: Item[] }
type CraftState = { inventory: Item[]; holders: Holder[]; counts: Map<Synergy, number> }
type Craft = {
  recipe: Recipe
  holder: Holder
  loose: Item[]
  held?: Item
  score: number
  planValue?: number
}

const recipes: Recipe[] = Object.entries(ItemRecipe).flatMap(([name, parts]) => {
  const result = name as Item
  if (parts?.length !== 2 || (UnholdableItems as readonly Item[]).includes(result)) return []
  return [{ result, parts: [parts[0], parts[1]] }]
})
const traitByItem: Partial<Record<Item, Synergy>> = SynergyGivenByItem
const itemRoles = {
  caster: new Set([Item.SOUL_DEW, Item.CHOICE_SPECS, Item.AQUA_EGG, Item.POKEMONOMICON, Item.POWER_LENS, Item.REAPER_CLOTH, Item.STAR_DUST]),
  striker: new Set([Item.MUSCLE_BAND, Item.PUNCHING_GLOVE, Item.RAZOR_FANG, Item.RAZOR_CLAW, Item.SCOPE_LENS, Item.DEEP_SEA_TOOTH, Item.RED_ORB]),
  tank: new Set([Item.ROCKY_HELMET, Item.POKE_DOLL, Item.ASSAULT_VEST, Item.MAX_REVIVE, Item.STICKY_BARB, Item.KINGS_ROCK])
}
const utility: Partial<Record<Item, number>> = {
  [Item.ABILITY_SHIELD]: 3, [Item.MAX_REVIVE]: 3, [Item.SOUL_DEW]: 3, [Item.SHELL_BELL]: 3,
  [Item.KINGS_ROCK]: 2, [Item.SHINY_CHARM]: 2, [Item.LOADED_DICE]: 2
}
const component = (item: Item) => ItemComponents.includes(item)
// Item policy options. Stacking fills the sturdiest fielded unit first; the meta list is what ranked players in the
// owner's replays built most often.
let tuning = { stack: false, meta: false, table: false }
type Effects = { overall: number; stars: Record<string, number>; held: Record<string, number>
  role: Record<string, { tank: number; striker: number; other: number }> }
// Round one was measured on v3 boards, round two on v5 boards.
let effects = measured as Effects
export function useItemRound(round: number) { effects = (round === 2 ? measuredSecond : measured) as Effects }
const metaItems = new Set([Item.SOUL_DEW, Item.MUSCLE_BAND, Item.SHELL_BELL, Item.KINGS_ROCK])

function remove(items: Item[], item: Item) {
  const index = items.indexOf(item)
  if (index >= 0) items.splice(index, 1)
}

function traitGain(state: CraftState, holder: Holder, trait: Synergy, familyOuting: boolean, preferred: readonly Synergy[]) {
  const unit = holder.unit
  const family = PkmFamily[unit.name]
  const ownsTrait = (other: Holder) => other.unit.types.has(trait) || other.items.some(item => traitByItem[item] === trait)
  if (ownsTrait(holder) || !familyOuting && state.holders.some(other => PkmFamily[other.unit.name] === family && ownsTrait(other))) {
    return -Infinity
  }
  const count = state.counts.get(trait) ?? 0
  const thresholds = SynergyTiersThresholds[trait] ?? []
  const nextTier = thresholds.indexOf(count + 1)
  if (nextTier >= 0) return 6 + nextTier * 3 + (preferred.includes(trait) ? 2 : 0)
  return preferred.includes(trait) && thresholds.includes(count + 2) && count >= 1 ? 2.5 : -Infinity
}

function holderScore(state: CraftState, holder: Holder, recipe: Recipe, held: Item | undefined,
  familyOuting: boolean, preferred: readonly Synergy[]) {
  const { unit, items } = holder
  const { result } = recipe
  if (items.includes(result) || !held && items.length >= 3 || !unit.canHoldItems) return -Infinity
  if (tuning.table && effects.role[result]) {
    // Measured change in fight win rate from adding this item to a unit like this one.
    const open = state.holders.filter(other => other.unit.canHoldItems)
    const sturdiest = open.every(other => other.unit.maxHP <= unit.maxHP)
    const strongest = open.every(other => other.unit.atk <= unit.atk)
    const role = effects.role[result]
    const finished = items.filter(item => !component(item)).length
    const expected = (sturdiest ? role.tank : strongest ? role.striker : role.other)
      * (effects.stars[String(Math.min(3, unit.stars))] ?? 1) * (effects.held[String(Math.min(2, finished))] ?? 1)
    return 3 + 100 * expected
  }
  const trait = traitByItem[result]
  if (trait) {
    return traitGain(state, holder, trait, familyOuting, preferred)
      + Math.min(1, (unit.stars - 1) / 2) - (items.length === 2 && !held ? 0.5 : 0)
  }
  const stats = ItemStats[result] ?? {}
  const durability = unit.maxHP / 120 + (unit.def + unit.speDef) / 14
  const damage = unit.atk / 7 + unit.speed / 40
  const backline = unit.positionY < 3 && unit.range > 1
  const guard = itemRoles.tank.has(result) || (stats[Stat.DEF] ?? 0) + (stats[Stat.SPE_DEF] ?? 0) >= 12
  const role = guard ? Math.min(2.8, durability * 0.85) + (unit.positionY === 3 ? 1.7 : -1)
    : itemRoles.caster.has(result) ? (backline ? 1.7 : 0) + (unit.maxPP >= 60 ? 1 : -0.8)
      : itemRoles.striker.has(result) ? Math.min(3.2, damage * 0.8) + (backline ? 0.8 : 0) : 1
  const durabilityBase = (stats[Stat.HP] ?? 0) / 65 + ((stats[Stat.DEF] ?? 0) + (stats[Stat.SPE_DEF] ?? 0)) / 22
  const damageBase = (stats[Stat.AP] ?? 0) / 28 + (stats[Stat.ATK] ?? 0) / 12 + (stats[Stat.PP] ?? 0) / 38
  const upgrades = (unit.stars - 1) * 0.65 + (held ? 0.6 : 0) - (!held && items.length === 2 && !tuning.stack ? 0.35 : 0)
  const sturdiest = tuning.stack && state.holders.every(other => other.items.length >= 3 || other.unit.maxHP <= unit.maxHP)
  const stacking = tuning.stack ? (sturdiest ? 3 : 0) + items.filter(item => !component(item)).length * 0.8 : 0
  return 2 + durabilityBase + damageBase + role + upgrades + (utility[result] ?? 0) + stacking + (tuning.meta && metaItems.has(result) ? 2 : 0)
}

function crafts(state: CraftState, familyOuting: boolean, preferred: readonly Synergy[]): Craft[] {
  const inventory = new Map<Item, number>()
  for (const item of state.inventory) {
    if (component(item)) inventory.set(item, (inventory.get(item) ?? 0) + 1)
  }
  const options: Craft[] = []
  for (const recipe of recipes) {
    const [first, second] = recipe.parts
    const hasFirst = inventory.has(first)
    const hasSecond = inventory.has(second)
    const available = hasFirst && hasSecond && (first !== second || inventory.get(first)! >= 2)
    if (!hasFirst && !hasSecond) continue
    for (const holder of state.holders) {
      // The drop command combines with the first component already on the unit.
      const held = holder.items.find(component)
      const partner = held === first ? second : held === second ? first : undefined
      if (held && partner && inventory.has(partner)) {
        const score = holderScore(state, holder, recipe, held, familyOuting, preferred)
        if (score >= 3) options.push({ recipe, holder, loose: [partner], held, score })
      }
      if (available) {
        const score = holderScore(state, holder, recipe, undefined, familyOuting, preferred)
        if (score >= 3) options.push({ recipe, holder, loose: [first, second], score })
      }
    }
  }
  return options.sort((a, b) => b.score - a.score)
}

function plan(state: CraftState, familyOuting: boolean, preferred: readonly Synergy[], diversify = false): Craft[] {
  const options = crafts(state, familyOuting, preferred)
  const shortlist = options.slice(0, 10)
  const alternative = diversify && shortlist.length && shortlist.every(option => option.recipe.result === shortlist[0].recipe.result)
    ? options.find(option => option.recipe.result !== shortlist[0].recipe.result) : undefined
  const value = (action: Craft) => {
    const { result } = action.recipe
    const inventory = [...state.inventory]
    for (const item of action.loose) remove(inventory, item)
    const items = [...action.holder.items]
    if (action.held) remove(items, action.held)
    items.push(result)
    const counts = new Map(state.counts)
    const trait = traitByItem[result]
    if (trait) counts.set(trait, (counts.get(trait) ?? 0) + 1)
    const holders = state.holders.map(holder => holder === action.holder ? { ...holder, items } : holder)
    const next = crafts({ inventory, holders, counts }, familyOuting, preferred)[0]
    return { ...action, planValue: action.score + (next?.score ?? 0) * 0.62 }
  }
  const ranked = shortlist.map(value).sort((a, b) => b.planValue - a.planValue)
  // Keep the existing best plan first, even if the additional recipe would rank higher.
  return alternative ? [...ranked, value(alternative)] : ranked
}

/** Spend only craftable components, using the same two equip paths as the client. */
export function runCraftPlanner(room: TrainingRoom, player: Player, preferredTraits: readonly Synergy[], combatCraft = false,
  options = { stack: false, meta: false, table: false }): void {
  tuning = options
  if (!player.items.some(component)) return
  const client = room.fakeClient(player.id)
  const familyOuting = room.state.specialGameRule === SpecialGameRule.FAMILY_OUTING
  for (let step = 0; step < 4; step++) {
    const holders = [...player.board.values()].filter(unit => unit.positionY > 0 && unit.canHoldItems)
      .map(unit => ({ unit, items: [...unit.items] }))
    const state = { inventory: [...player.items], holders, counts: player.synergies.toMap() }
    let crafted = false
    const look = combatCraft && step === 0 && room.state.stageLevel >= 20
    const candidates = plan(state, familyOuting, preferredTraits, look)
    const probe = look ? chooseCombatCraft(room, player, candidates) : undefined
    const regular = candidates.slice(0, 10).filter(option => option !== probe)
    for (const option of probe ? [probe, ...regular] : regular) {
      const spent = option.loose[0]
      const before = player.items.filter(item => item === spent).length
      const { unit } = option.holder
      if (option.held) {
        room.equip(client, option.loose[0], unit.positionX, unit.positionY)
        crafted = player.items.filter(item => item === spent).length < before
      } else {
        room.dispatcher.dispatch(new OnDragDropCombineCommand(), {
          client, detail: { itemA: option.recipe.parts[0], itemB: option.recipe.parts[1] }
        })
        crafted = player.items.filter(item => item === spent).length < before
        if (crafted) room.equip(client, option.recipe.result, unit.positionX, unit.positionY)
      }
      if (crafted) break
    }
    if (!crafted) break
  }
}

/** Measured value of one finished item on one unit, given the other units that could hold it. Undefined if never measured. */
export function measuredHolderValue(item: Item, unit: Pokemon, peers: readonly Pokemon[]) {
  const role = effects.role[item]
  if (!role) return
  const sturdiest = peers.every(other => other.maxHP <= unit.maxHP)
  const strongest = peers.every(other => other.atk <= unit.atk)
  const finished = [...unit.items].filter(held => !component(held)).length
  return 100 * (sturdiest ? role.tank : strongest ? role.striker : role.other)
    * (effects.stars[String(Math.min(3, unit.stars))] ?? 1) * (effects.held[String(Math.min(2, finished))] ?? 1)
}

/** What an item on offer is worth to this board: a finished item by its best holder, a component by the best item it can complete. */
export function measuredItemValue(item: Item, player: Player) {
  const fielded = [...player.board.values()].filter(unit => unit.positionY > 0 && unit.canHoldItems)
  const best = (finishedItem: Item) => Math.max(0, ...fielded.filter(unit => unit.items.size < 3 && !unit.items.has(finishedItem))
    .map(unit => measuredHolderValue(finishedItem, unit, fielded) ?? 0))
  if (effects.role[item]) return best(item)
  if (!component(item)) return
  const owned = new Set<Item>([...player.items, ...fielded.flatMap(unit => [...unit.items])].filter(component))
  let ready = 0
  const later: number[] = []
  for (const recipe of recipes) {
    const partner = recipe.parts[0] === item ? recipe.parts[1] : recipe.parts[1] === item ? recipe.parts[0] : undefined
    if (!partner) continue
    const value = best(recipe.result)
    if (owned.has(partner)) ready = Math.max(ready, value)
    else later.push(value)
  }
  later.sort((a, b) => b - a)
  // A component that completes an item now is worth that item. Otherwise it is worth half of what it usually leads to.
  return Math.max(ready, later.slice(0, 3).reduce((sum, value) => sum + value, 0) / Math.max(1, Math.min(3, later.length)) / 2)
}
