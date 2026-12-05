import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { type CountEvolutionRule, EvolutionType } from "../.full-upstream/app/types/EvolutionRules"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import { getBuyPrice, getSellPrice } from "../.full-upstream/app/models/shop"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import type { Action, TrainingRoom } from "./room"

export const economicKinds = ["buy", "reroll", "xp"] as const
export type EconomicKind = typeof economicKinds[number]
export const featureNames = ["bias", "life", "gold", "townTime", "benchLiquidity", "leftAfterSpend",
  "immediateCountUpgrade", "xpBuysToSlot", "fieldableBench", "legalBuyCount"] as const
type Rows = Record<EconomicKind, readonly number[]>
export type EconomicFeatures = Partial<Rows>
export const townEconomyWidth = featureNames.length
export const townEconomyWeightLimit = .2
const unit = (value: number) => Math.max(0, Math.min(1, value))

export type TownEconomyScope = { townEconomyFromStage?: number; townEconomyThroughStage?: number }

export function inTownEconomyScope(stage: number, phase: GamePhaseState, scope: TownEconomyScope = {}) {
  return phase === GamePhaseState.TOWN &&
    stage >= (scope.townEconomyFromStage ?? 20) && stage <= (scope.townEconomyThroughStage ?? 20)
}

export function marketFeatures(room: TrainingRoom, player: Player, actions: readonly Action[]): EconomicFeatures {
  const rule = room.state.specialGameRule
  const gold = player.money
  const units = [...player.board.values()]
  const ready = units.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)
  const buys = actions.filter(action => action.type === "buy")
  const costs = buys.map(action => getBuyPrice(player.shop[action.index!], rule))
  const cashable = actions.filter(action => action.type === "sell").reduce((sum, action) => {
    const unit = player.board.get(action.id!)
    return sum + (unit && unit.positionY === 0 && unit.items.size === 0 ? getSellPrice(unit, rule) : 0)
  }, 0)
  const upgrade = buys.some(action => {
    const name = player.shop[action.index!]
    const matching = units.filter(unit => unit.name === name)
    const evolution = matching[0]?.evolutionRule
    return !(name === Pkm.BERGMITE && units.some(unit => unit.name === Pkm.AVALUGG || unit.name === Pkm.HISUI_AVALUGG)) &&
      matching[0]?.hasEvolution && evolution?.type === EvolutionType.COUNT && matching.length + 1 === (evolution as CountEvolutionRule).numberRequired
  })
  const experience = player.experienceManager
  const xpCost = getLevelUpCost(rule)
  const gap = Math.max(0, experience.expNeeded - experience.experience)
  const nextSlot = ready.length && experience.canLevelUp() &&
    getMaxTeamSize(experience.level + 1, rule) > getMaxTeamSize(experience.level, rule)
  const features = (cost: number) => [1, unit(player.life / 100), unit(gold / 15), unit(room.state.time / 35000),
    unit(cashable / 12), unit((gold - cost) / 15), Number(upgrade), nextSlot ? unit(Math.ceil(gap / 4) / 8) : 0,
    unit(ready.length / 6), unit(buys.length / 8)]
  return {
    // A single marginal logit must never selectively change a mixed free/paid
    // buy group, because doing so would alter the ordinary target conditional.
    ...(costs.length && costs.every(cost => cost > 0) ? { buy: features(Math.min(...costs)) } : {}),
    ...(player.shopFreeRolls === 0 && actions.some(action => action.type === "reroll") ? { reroll: features(1) } : {}),
    ...(xpCost > 0 && actions.some(action => action.type === "xp") ? { xp: features(xpCost) } : {}),
  }
}

