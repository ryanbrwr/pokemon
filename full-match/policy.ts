import { readFileSync } from "node:fs"

export const policyBounds = {
  freeSpendUntil: [4, 8], earlyReserve: [0, 24], healthyReserve: [18, 50],
  lateReserve: [0, 46], healthToRollDown: [24, 58],
  midRolls: [2, 13], lateRolls: [7, 27],
  levelPace: [-2, 2], levelNineStage: [21, 28],
  xpReserve: [0, 20], pairValue: [3, 20], traitValue: [3, 15],
  carryItems: [0, 7], componentHoldUntil: [2, 8], searchDepth: [0, 4],
  carouselPreference: [0, 5], saveForNine: [0, 1], economySearch: [0, 2],
  lateBank: [0, 3], lateMarket: [0, 2], lateCraft: [0, 2], lateDraft: [0, 1], lateCarousel: [0, 5],
  marketDiscipline: [0, 2], roleLineup: [0, 2], fittedLineup: [0, 3], legalFormation: [0, 1],
  lateLineup: [0, 2], lateCombat: [0, 1], eliteArchetypes: [0, 1], tempoRepair: [0, 1], lineupProgression: [0, 2], draftRoles: [0, 1], craftPlanner: [0, 1], combatCraft: [0, 1], traitRewardFit: [0, 1], pveTactics: [0, 1], lateHorizon: [0, 3], combatLineup: [0, 3], verticalPlan: [0, 1], formationTrials: [0, 2], carryTransition: [0, 1], inspectShopBeforeRolling: [0, 1]
} as const
export type Policy = Record<keyof typeof policyBounds, number>
export const baselinePolicy: Readonly<Policy> = {
  freeSpendUntil: 5, earlyReserve: 10, healthyReserve: 38, lateReserve: 0, healthToRollDown: 36,
  midRolls: 5, lateRolls: 21, levelPace: 0, levelNineStage: 25, xpReserve: 12,
  pairValue: 6, traitValue: 7, carryItems: 0, componentHoldUntil: 7, searchDepth: 0,
  carouselPreference: 0, saveForNine: 0, economySearch: 0,
  lateBank: 0, lateMarket: 0, lateCraft: 0, lateDraft: 0, lateCarousel: 0,
  marketDiscipline: 0, roleLineup: 0, fittedLineup: 0, legalFormation: 0,
  lateLineup: 0, lateCombat: 0, eliteArchetypes: 0, tempoRepair: 0, lineupProgression: 0, draftRoles: 0, craftPlanner: 0, combatCraft: 0, traitRewardFit: 0, pveTactics: 0, lateHorizon: 0, combatLineup: 0, verticalPlan: 0, formationTrials: 0, carryTransition: 0, inspectShopBeforeRolling: 0
}
const file = process.env.PAC_FULL_POLICY
export const deployedPolicy = file ? readPolicy(file) : baselinePolicy

export function readPolicy(path: string): Readonly<Policy> {
  const saved = JSON.parse(readFileSync(path, "utf8"))
  // Retain compatibility with profiles trained before the optional search settings.
  const policy = {
    carouselPreference: 0, saveForNine: 0, economySearch: 0,
    lateBank: 0, lateMarket: 0, lateCraft: 0, lateDraft: 0, lateCarousel: 0,
    marketDiscipline: 0, roleLineup: 0, fittedLineup: 0, legalFormation: 0,
    lateLineup: 0, lateCombat: 0, eliteArchetypes: 0, tempoRepair: 0, lineupProgression: 0, draftRoles: 0, craftPlanner: 0, combatCraft: 0, traitRewardFit: 0, pveTactics: 0, lateHorizon: 0, combatLineup: 0, verticalPlan: 0, formationTrials: 0, carryTransition: 0, inspectShopBeforeRolling: 0,
    ...saved
  }
  for (const key of Object.keys(policyBounds) as (keyof Policy)[]) {
    const [min, max] = policyBounds[key]
    if (!Number.isInteger(policy[key]) || policy[key] < min || policy[key] > max) {
      throw new Error("Invalid opponent policy setting " + key)
    }
  }
  return Object.freeze(policy)
}
