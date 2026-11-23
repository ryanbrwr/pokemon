import { RarityProbabilityPerLevel, SHOP_SIZE } from "../.full-upstream/app/config"
import { getRegularsTier1 } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { PRECOMPUTED_POKEMONS_PER_RARITY } from "../.full-upstream/app/models/precomputed/precomputed-rarity"
import { Rarity } from "../.full-upstream/app/types/enum/Game"

const shopRarities = [Rarity.COMMON, Rarity.UNCOMMON, Rarity.RARE, Rarity.EPIC, Rarity.ULTRA]
const populations = shopRarities.map(rarity => getRegularsTier1(PRECOMPUTED_POKEMONS_PER_RARITY[rarity]).length)
type UpgradeTarget = { rarity: Rarity; needed: number; value: number; price: number }
type Situation = {
  stage: number
  hp: number
  cash: number
  reserve: number
  level: number
  xpGap: number
  canLevel: boolean
  fielded: number
  losses: number
  rollBudget: number
  freeRolls: number
  income: (bank: number) => number
  slotValue: number
  marketNeed: number
  targets: UpgradeTarget[]
}

type Schedule =
  | { action: "roll"; reserve: number; rolls: number }
  | { action: "level"; reserve: number; rolls: number }
  | { action: "bank"; reserve: number; rolls: number; wait: number }

function expectedUpgrade(level: number, rolls: number, purchaseCash: number, targets: UpgradeTarget[], marketNeed: number) {
  if (rolls <= 0 || purchaseCash <= 0) return 0
  const rates = RarityProbabilityPerLevel[level] ?? RarityProbabilityPerLevel[9]
  const gains = targets.flatMap(target => {
    const index = shopRarities.indexOf(target.rarity)
    if (index === -1 || target.price * target.needed > purchaseCash) return []
    // The public rarity distribution is known. Use a uniform estimate within
    // tier, without accessing other players' bench, shops, or future rolls.
    const mean = rolls * SHOP_SIZE * (rates[index] ?? 0) / Math.max(1, populations[index])
    const hit = target.needed <= 1 ? 1 - Math.exp(-mean) : 1 - Math.exp(-mean) * (1 + mean)
    return [hit * target.value]
  }).sort((a, b) => b - a)
  const highTierRate = (rates[3] ?? 0) + 1.5 * (rates[4] ?? 0)
  const pivot = marketNeed * (1 - Math.exp(-rolls * highTierRate * 0.31)) * Math.min(1, purchaseCash / 9)
  return (gains[0] ?? 0) + (gains[1] ?? 0) * 0.6 + pivot
}

/** Score cash use across the current prep and up to two observed-income cycles. */
export function planLateHorizon(situation: Situation): Schedule | undefined {
  const { stage, hp, cash, level, xpGap, losses, freeRolls, targets, marketNeed, rollBudget } = situation
  if (stage < 16 || stage > 29 || level < 6 || situation.fielded < level - 1) return
  const nextDamage = Math.ceil(stage / 2) + Math.max(4, situation.fielded - 2)
  const danger = hp <= nextDamage * (losses >= 2 ? 2 : 1) + 4
  const reserve = danger ? 0 : Math.min(situation.reserve, stage >= 23 ? 16 : 30, Math.max(0, cash - 5))
  const spend = Math.max(0, cash - reserve)
  const nowRolls = Math.min(Math.max(1, rollBudget), Math.max(0, spend - 7) + freeRolls)
  const burn = expectedUpgrade(level, nowRolls, spend, targets, marketNeed) - Math.max(0, nowRolls - freeRolls) * 0.13
  let winner: Schedule = { action: "roll", reserve, rolls: nowRolls }
  let value = burn + (danger ? 3.5 : 0)

  if (situation.canLevel) {
    let bank = cash
    let income = 0
    const maxWait = danger ? 0 : losses >= 2 ? 1 : 2
    for (let wait = 0; wait <= maxWait; wait++) {
      const cost = Math.ceil(Math.max(0, xpGap - 2 * wait) / 4) * 4
      const left = bank - cost
      if (left >= 0) {
        const rollAfter = Math.min(rollBudget, Math.max(0, left - 7) + (wait === 0 ? freeRolls : 0))
        const upgrade = expectedUpgrade(level + 1, rollAfter, left, targets, marketNeed)
        const seat = situation.slotValue * (wait === 0 ? 1 : wait === 1 ? 0.73 : 0.52)
        const market = upgrade * (wait === 0 ? 1 : wait === 1 ? 0.85 : 0.72)
        const quality = seat + market - 0.105 * cost - wait * (losses * 1.8 + nextDamage / Math.max(hp, 1) * 6)
        if (quality > value + 0.8) {
          value = quality
          winner = wait === 0
            ? { action: "level", reserve: Math.min(reserve, Math.max(0, left - 5)), rolls: rollAfter }
            : { action: "bank", reserve: Math.max(reserve, cost - income + 4), rolls: freeRolls, wait }
        }
      }
      const incoming = situation.income(bank)
      income += incoming
      bank += incoming
    }
  }
  // Preserve established income/timing when none of the evaluated actions
  // identifies a meaningful board path.
  if (winner.action === "roll" && !danger && (nowRolls === 0 || burn < 2.1)) return
  return winner
}
