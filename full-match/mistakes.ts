import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { Item, ItemComponents, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { Transfer, type IDragDropItemMessage } from "../.full-upstream/app/types"
import { ExpTable, SynergyTiersThresholds } from "../.full-upstream/app/config"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { EvolutionManager } from "../.full-upstream/app/core/evolution-logic/evolution-manager"
import { captureSide } from "../replays"
import { fight } from "../engine"
import type { Scenario, Side } from "../types"
import type { TrainingRoom } from "./room"

export type Correction = { stage: number; action: string; move: string; why: string }
type Upgrade = { name: Pkm; unit: Pkm; cost: number }
export const nameOf = (name: string) => name.toLowerCase().replace(/(^|_)\w/g, word => word.replace("_", " ").toUpperCase())
export const watchedActions = new Set<string | number>([Transfer.REFRESH, Transfer.LEVEL_UP, Transfer.DRAG_DROP_ITEM])

export function upgradeInShop(room: TrainingRoom, player: Player, index?: number): Upgrade | undefined {
  const units = [...player.board.values()]
  for (const name of index === undefined ? player.shop : [player.shop[index]]) {
    if (name === Pkm.DEFAULT) continue
    const cost = getBuyPrice(name, room.state.specialGameRule)
    if (player.money < cost) continue
    const copy = PokemonFactory.createPokemonFromName(name)
    if (copy.evolutionRule?.type !== EvolutionRuleType.COUNT || !EvolutionManager.canEvolveIfGettingOne(copy, player)) continue
    const unit = units.find(p => p.positionY > 0 && p.name === name && !p.items.has(Item.EVIOLITE))
    if (unit) return { name, unit: unit.name, cost }
    const replaces = copy.evolution !== Pkm.DEFAULT && units.find(p => p.positionY > 0 && !p.items.has(Item.EVIOLITE) && PkmFamily[p.name] === PkmFamily[name] && p.stars === copy.stars)
    if (replaces) return { name, unit: replaces.name, cost }
  }
}

function itemComparison(room: TrainingRoom, me: Player, before: Side, targetId: string, item: Item): Omit<Correction, "stage"> | undefined {
  const played = captureSide(me)
  const target = played.units.find(p => p.id === targetId)
  const original = before.units.find(p => p.id === targetId)
  // Compare simple assignments only. Combining and on-drop evolutions have additional effects.
  if (!target || !original || target.name !== original.name || !target.items.includes(item)
    || JSON.stringify(target.stats) !== JSON.stringify(original.stats)
    || original.items.includes(item) || target.items.length !== original.items.length + 1
    || me.items.includes(item) && before.items.filter(i => i === item).length === me.items.filter(i => i === item).length
    || SynergyGivenByItem[item] || (ItemComponents as readonly Item[]).includes(item)) return
  const opponents = room.opponents().filter(p => room.getTeamSize(p.board) >= 3)
    .sort((a, b) => b.life - a.life).slice(0, 3).map(captureSide)
  if (opponents.length < 2) return
  const candidates = before.units.filter(p => p.id !== targetId && p.y > 0 && p.items.length < 3 && !p.items.includes(item))
    .sort((a, b) => (b.stats?.maxHP ?? 0) - (a.stats?.maxHP ?? 0)).slice(0, 4)
  if (!candidates.length) return

  const stage = room.state.stageLevel
  const scenario: Scenario = {
    id: "item-review", label: "", stage, hp: me.life, gold: me.money, shop: [],
    xp: 0, freeRolls: 0, additions: [], player: played, opponent: opponents[0],
    original: "", weather: "", rule: room.state.specialGameRule || null, playerWasRed: false
  }
  const seeds = [stage * 877, stage * 877 + 1, stage * 877 + 2]
  const samples = (board: Side) => opponents.flatMap(opp => seeds.map(seed => fight(scenario, board, opp, seed).hpSwing))
  const baseline = samples(played)
  const results = candidates.map(candidate => {
    const alternative = {
      ...played, units: played.units.map(unit => unit.id === targetId ? { ...unit, items: original.items }
        : unit.id === candidate.id ? { ...unit, items: [...unit.items, item] } : unit)
    }
    const differences = samples(alternative).map((value, index) => value - baseline[index])
    return {
      name: candidate.name,
      average: differences.reduce((sum, value) => sum + value, 0) / differences.length,
      improved: differences.filter(value => value > 0).length,
      worse: differences.filter(value => value < 0).length
    }
  }).sort((a, b) => b.average - a.average)
  const best = results[0]
  if (best.average < 4 || best.improved < Math.ceil(baseline.length * 0.67) || best.worse > 1) return
  return {
    action: "Item placement",
    move: `Put ${nameOf(item)} on ${nameOf(best.name)} instead of ${nameOf(target.name)}.`,
    why: `That placement did better in ${best.improved} of ${baseline.length} matched simulations against current opponents, averaging +${best.average.toFixed(1)} HP swing.`
  }
}

export function reviewAction(
  room: TrainingRoom, type: string | number, player: Player, message: unknown, perform: () => unknown
): Correction | undefined {
  if (room.state.phase !== GamePhaseState.PICK || !player.alive || room.state.gameFinished) {
    perform()
    return
  }
  const stage = room.state.stageLevel
  const gold = player.money
  const level = player.experienceManager.level
  const xp = player.experienceManager.experience
  const upgrade = type === Transfer.DRAG_DROP_ITEM ? undefined : upgradeInShop(room, player)
  const drop = message as IDragDropItemMessage | undefined
  const target = type === Transfer.DRAG_DROP_ITEM && drop?.zone === "board" && Number.isInteger(drop.index)
    ? player.getPokemonAt(drop.index % 8, Math.floor(drop.index / 8)) : undefined
  // The original client has separate bench/board zone names. Its index is absolute on both.
  const normalized = target ?? (type === Transfer.DRAG_DROP_ITEM && drop && typeof drop.zone === "string"
    && !["flower-pot-zone", "berry-tree-zone"].includes(drop.zone) && Number.isInteger(drop.index)
    ? player.getPokemonAt(drop.index % 8, Math.floor(drop.index / 8)) : undefined)
  const item = normalized && drop?.id && player.items.includes(drop.id) ? drop.id : undefined
  const targetId = normalized?.id
  const before = item && room.getTeamSize(player.board) >= 3 ? captureSide(player) : undefined
  const previousShop = type === Transfer.REFRESH ? [...player.shop] : []
  const xpNeeded = (ExpTable[level] ?? Infinity) - xp
  const board = [...player.board.values()]
  const nextSlot = type === Transfer.REFRESH && xpNeeded > 0 && xpNeeded <= 4 && gold >= 4
    && player.experienceManager.canLevelUp()
    && room.getTeamSize(player.board) === getMaxTeamSize(level, room.state.specialGameRule)
    ? board.find(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize && unit.stars >= 2
      && !board.some(other => other.positionY > 0 && PkmFamily[other.name] === PkmFamily[unit.name])
      && [...unit.types].some(trait => (SynergyTiersThresholds[trait] ?? []).includes((player.synergies.get(trait) ?? 0) + 1)))
    : undefined
  perform()

  if (type === Transfer.REFRESH && upgrade && previousShop.includes(upgrade.name) && !player.shop.includes(upgrade.name)) {
    return {
      stage, action: "Reroll", move: `Buy ${nameOf(upgrade.name)} for ${upgrade.cost}g before rerolling.`,
      why: `That copy would have upgraded your fielded ${nameOf(upgrade.unit)}. The refresh removed a guaranteed upgrade.`
    }
  }

  if (type === Transfer.REFRESH && nextSlot && player.money < 4) {
    return {
      stage, action: "Reroll", move: `Buy XP and field ${nameOf(nextSlot.name)} before rerolling.`,
      why: "You were one XP purchase from another slot. Your benched upgrade also activates a trait tier. The reroll spent the gold for that guaranteed board improvement."
    }
  }

  if (type === Transfer.LEVEL_UP && upgrade && gold !== player.money && player.experienceManager.level === level
    && player.money < upgrade.cost) {
    const remainingXp = (ExpTable[level] ?? Infinity) - xp
    return {
      stage, action: "XP purchase", move: `Buy ${nameOf(upgrade.name)} before spending 4g on XP.`,
      why: `You were ${remainingXp} XP from the next slot. This purchase added no slot and made a guaranteed upgrade unaffordable.`
    }
  }

  if (before && targetId && item) {
    const comparison = itemComparison(room, player, before, targetId, item)
    if (comparison) return { stage, ...comparison }
  }
}
