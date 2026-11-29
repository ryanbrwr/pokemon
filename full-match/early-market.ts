import { EvolutionManager } from "../.full-upstream/app/core/evolution-logic/evolution-manager"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import type { Option } from "./reinforcement"
import type { Action, TrainingRoom } from "./room"

export const marketKinds = ["buy", "remove"] as const
export type MarketKind = typeof marketKinds[number]
export const targetFields = ["immediateCountEvolution", "evolvesToTwoStars", "evolvesToThreeStars",
  "otherOrUnknownUpgradeTier", "offerCost", "spendNow", "shareOfWallet", "projectedRefillSlots",
  "projectedRetainedOffers", "projectedRetainedOwnedCopies", "projectedRetainedUpgradeOffers",
  "alreadyLocked"] as const
export const kindFields = ["anyImmediateCountEvolution", "bestTwoStarUpgrade", "bestThreeStarUpgrade",
  "meanOfferCost", "meanGoldSpent", "meanProjectedRefillSlots", "meanProjectedRetainedOwnedCopies",
  "bestRetainedUpgradeOpportunity", "alreadyLocked"] as const
export type MarketWeights = Record<MarketKind, { kind: number[]; target: number[] }>
export const marketHeads = ["kind", "target"] as const
export const marketWeightLimit = 2

export const zeroMarket = (): MarketWeights => ({
  buy: { kind: Array(kindFields.length).fill(0), target: Array(targetFields.length).fill(0) },
  remove: { kind: Array(kindFields.length).fill(0), target: Array(targetFields.length).fill(0) },
})

export function validMarketWeights(value: unknown, bound = marketWeightLimit): value is MarketWeights {
  if (!value || typeof value !== "object") return false
  const weights = value as MarketWeights
  return marketKinds.every(kind => marketHeads.every(head => {
    const row = weights[kind]?.[head]
    const width = head === "kind" ? kindFields.length : targetFields.length
    return Array.isArray(row) && row.length === width && row.every(weight =>
      Number.isFinite(weight) && Math.abs(weight) <= bound)
  }))
}

export function inEarlyMarketScope(stage: number, phase: GamePhaseState) {
  return phase === GamePhaseState.FIGHT && stage >= 4 && stage <= 8
}

const usableOffer = (name: Pkm) => name !== Pkm.DEFAULT && name !== Pkm.MAGIKARP

// The native count check is side effect free. Divergent branches with different
// possible star tiers stay unknown so annotation never samples the evolution.
function upgradeTier(copy: Pokemon) {
  const destinations = copy.evolutionRule.divergentEvolution ? copy.evolutions : [copy.evolution]
  const tiers = new Set(destinations.filter(name => name !== Pkm.DEFAULT).map(name => getPokemonData(name).stars))
  return tiers.size === 1 ? tiers.values().next().value : undefined
}

export function annotateEarlyMarket(room: TrainingRoom, p: Player, actions: readonly Action[], options: Option[]) {
  if (!inEarlyMarketScope(room.state.stageLevel, room.state.phase)) return
  if (actions.length !== options.length) throw new Error("The early market annotation changed legal action count.")
  const legalBuySlots = new Set(actions.filter(action => action.type === "buy").map(action => action.index))
  const ownedCopies = new Map<Pkm, Pokemon[]>()
  for (const unit of p.board.values()) {
    if (unit.items.has(Item.EVIOLITE)) continue
    const copies = ownedCopies.get(unit.name) ?? []
    copies.push(unit)
    ownedCopies.set(unit.name, copies)
  }
  const shop = [...p.shop]
  const immediate = shop.map((name, slot) => legalBuySlots.has(slot) && ownedCopies.get(name)?.find(unit =>
    unit.evolutionRule.type === EvolutionRuleType.COUNT && EvolutionManager.canEvolveIfGettingOne(unit, p)))
  for (const [index, action] of actions.entries()) {
    if (action.type !== "buy" && action.type !== "remove") continue
    if (options[index].kind !== action.type || action.index === undefined) throw new Error("Market menu order changed.")
    const slot = action.index
    const name = shop[slot]
    const price = getBuyPrice(name, room.state.specialGameRule)
    const paid = action.type === "buy" ? price : 0
    // Project the ordinary next refresh if the current command were the last
    // shop action. The native remove command locks the remaining offers.
    const afterLock = action.type === "remove" || p.shopLocked
    const retainedSlots = afterLock ? shop.flatMap((offer, i) => i !== slot && usableOffer(offer) ? [i] : []) : []
    const retained = retainedSlots.length
    const retainedOwned = retainedSlots.filter(i => ownedCopies.has(shop[i])).length
    const retainedUpgrades = retainedSlots.filter(i => !!immediate[i]).length
    const refillSlots = shop.length - retained
    const copy = immediate[slot]
    const tier = copy ? upgradeTier(copy) : undefined
    options[index].earlyMarket = [
      Number(!!copy), Number(tier === 2), Number(tier === 3), Number(!!copy && tier !== 2 && tier !== 3),
      price / 10, paid / 10, p.money ? Math.min(1, paid / p.money) : 0,
      refillSlots / shop.length, retained / shop.length, retainedOwned / shop.length, retainedUpgrades / shop.length,
      Number(p.shopLocked),
    ]
  }
}

export function marketAggregate(options: readonly Option[], kind: MarketKind) {
  const rows = options.flatMap(option => option.kind === kind && option.earlyMarket ? [option.earlyMarket] : [])
  if (!rows.length) return
  const max = (feature: number) => Math.max(...rows.map(row => row[feature]))
  const avg = (feature: number) => rows.reduce((sum, row) => sum + row[feature], 0) / rows.length
  return [max(0), max(1), max(2), avg(4), avg(5), avg(7), avg(9), max(10), rows[0][11]]
}
