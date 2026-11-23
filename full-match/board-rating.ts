import { SynergyTiersThresholds } from "../.full-upstream/app/config"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { ItemComponents } from "../.full-upstream/app/types/enum/Item"
import type { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { roleProfile } from "./draft-fit"

export const boardFeatureNames = ["slots", "stars", "completed items", "components", "frontline", "secondary frontline",
  "carry", "secondary damage", "support", "diversity", "combined tiers", "third tiers", "high rarity"]

// Fit on native combat outcomes from eight separate local lobby seeds.
// The training opponents use the 1400–1449 anchor band.
const weights = [0.124367, 0.209580, 0.571946, -0.124369, -0.083999, 0.077418,
  0.392980, 0.627919, 0.049479, -0.128390, 0.053562, 0.307381, 0.372779]

export function boardFeatures(team: readonly Pokemon[], counts: ReadonlyMap<Synergy, number>) {
  let stars = 0, completed = 0, components = 0, support = 0, rare = 0
  const tanks: number[] = []
  const damage: number[] = []
  for (const unit of team) {
    const roles = roleProfile(unit)
    tanks.push(roles.tank)
    damage.push(roles.damage)
    support += roles.support
    for (const item of unit.items) {
      if (ItemComponents.includes(item)) components++
      else completed++
    }
    stars += unit.stars
    rare += Number(unit.rarity === "LEGENDARY" || unit.rarity === "ULTRA")
  }
  const tiers = [...counts].map(([trait, count]) => SynergyTiersThresholds[trait].filter(threshold => count >= threshold).length)
  tanks.sort((a, b) => b - a)
  damage.sort((a, b) => b - a)
  return [tanks.length, stars / 2, completed, components, (tanks[0] ?? 0) / 7, (tanks[1] ?? 0) / 7,
    (damage[0] ?? 0) / 6, (damage[1] ?? 0) / 6, support / 5, tiers.filter(tier => tier >= 1).length,
    tiers.reduce((sum, tier) => sum + tier, 0), 2 * tiers.filter(tier => tier >= 3).length, rare]
}

const swapWeights = [0, 0.265344, 0, 0, 0.013066, 0.000417, 0.009505, 0.024573,
  -0.002827, -0.023839, 0.258219, 0.185071, 0.006310]

export function fittedBoardStrength(team: readonly Pokemon[], counts: ReadonlyMap<Synergy, number>, matchedSwaps: boolean) {
  const fitted = matchedSwaps ? swapWeights : weights
  return boardFeatures(team, counts).reduce((sum, value, index) => sum + value * fitted[index], 0)
}
