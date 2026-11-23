import { RarityProbabilityPerLevel, SHOP_SIZE, SynergyTiersThresholds } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { PRECOMPUTED_POKEMONS_DATA } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { Rarity } from "../.full-upstream/app/types/enum/Game"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import type { Plan } from "./agent"
import type { TrainingRoom } from "./room"

const tiers = [Rarity.COMMON, Rarity.UNCOMMON, Rarity.RARE, Rarity.EPIC, Rarity.ULTRA]
const catalog = Object.entries(PRECOMPUTED_POKEMONS_DATA).flatMap(([name, value]) =>
  value && value.stars === 1 && tiers.includes(value.rarity) ? [{ ...value, name: name as Pkm }] : [])
const populations = tiers.map(rarity => catalog.filter(unit => !unit.additional && !unit.regional && unit.rarity === rarity).length)
const commitments = new WeakMap<Player, Synergy>()
const family = (name: Pkm) => PkmFamily[name] ?? name
type Option = { name: Pkm; chance: number; quality: number }
type Path = { trait: Synergy; depth: number; value: number; options: Option[]; bench: Pokemon[]; typed: Pokemon[] }

export function applyVerticalPlan(room: TrainingRoom, player: Player, plan: Plan): Plan {
  const stage = room.state.stageLevel
  if (stage < 8 || stage > 29) return plan
  const owned = [...player.board.values()].filter(unit => unit.canBePlaced && unit.doesCountForTeamSize)
  const fielded = owned.filter(unit => unit.positionY > 0)
  if (fielded.length < 4) return plan
  const shop = new Set(player.shop)
  const enabled = new Set([...room.state.additionalPokemons, ...player.regionalPokemons])
  const overlaps = new Map<Pkm, number>()
  for (const enemy of room.state.players.values()) if (enemy !== player && enemy.alive) {
    for (const unit of enemy.board.values()) if (unit.positionY > 0) {
      const key = family(unit.name)
      overlaps.set(key, (overlaps.get(key) ?? 0) + 1)
    }
  }
  const capacity = getMaxTeamSize(player.experienceManager.level, room.state.specialGameRule)
  const projectedCapacity = Math.min(9, capacity + (stage <= 17 ? 2 : 1))
  const rate = RarityProbabilityPerLevel[Math.min(9, player.experienceManager.level + Number(stage < 21))]
  const goal = commitments.get(player)
  const paths: Path[] = []
  for (const [trait, current] of player.synergies) {
    if (current < 2) continue
    const thresholds = SynergyTiersThresholds[trait]
    if (!thresholds) continue
    const typed = fielded.filter(unit => unit.types.has(trait))
    if (!typed.length) continue
    const currentFamilies = new Set(typed.map(unit => family(unit.name)))
    const bonusCounts = Math.max(0, current - currentFamilies.size)
    const bench = [...new Map(owned.filter(unit => unit.positionY === 0 && unit.types.has(trait)
      && !currentFamilies.has(family(unit.name))).sort((a, b) => a.stars - b.stars)
      .map(unit => [family(unit.name), unit])).values()]
    const optionMap = new Map<Pkm, Option>()
    for (const option of catalog) {
      if (!option.types.includes(trait) || (option.additional || option.regional) && !enabled.has(option.name)) continue
      const key = family(option.name)
      if (currentFamilies.has(key) || bench.some(unit => family(unit.name) === key)) continue
      const tierIndex = tiers.indexOf(option.rarity)
      const exposure = stage < 17 ? 6 : 4
      const mean = exposure * SHOP_SIZE * (rate[tierIndex] ?? 0) /
        Math.max(1, populations[tierIndex]) / (1 + (overlaps.get(key) ?? 0) * 0.35)
      const chance = shop.has(option.name) ? 1 : 1 - Math.exp(-mean)
      if (chance < 0.045) continue
      const ownCopy = owned.some(unit => family(unit.name) === key)
      const quality = chance * (1 + option.hp / 240 + tierIndex * 0.15) + (ownCopy ? 0.3 : 0)
      if (!optionMap.has(key) || optionMap.get(key)!.quality < quality) optionMap.set(key, { name: option.name, chance, quality })
    }
    const options = [...optionMap.values()].sort((a, b) => b.quality - a.quality)
    const shopTargets = options.filter(unit => shop.has(unit.name))
    const core = typed.reduce((sum, unit) => sum + (unit.stars >= 2 ? 0.9 : 0) + unit.items.size * 0.48, 0)
    const highest = thresholds.findLast(threshold => threshold <= current) ?? 0
    for (const [index, depth] of thresholds.entries()) {
      if (depth < 4 || depth < highest || depth > projectedCapacity + bonusCounts || depth - current > 3) continue
      const missing = Math.max(0, depth - current - bench.length - shopTargets.length)
      const projected = options.filter(unit => unit.chance < 1)
      const budget = (player.life >= 50 ? 1.45 : 0.75) + Math.min(0.55, player.money / 100)
      if (missing > Math.ceil(budget) || missing > projected.length) continue
      const searchCost = projected.slice(0, missing).reduce((sum, unit) => sum + (1 - unit.chance), 0)
      const value = (index + 1) * 2.5 + Math.min(8, core) + current * 0.5 -
        Math.max(0, depth - current) * 0.8 - searchCost * 3 +
        (plan.traits.includes(trait) ? 0.55 : 0) + (goal === trait ? 1.5 : 0)
      paths.push({ trait, depth, value, options, bench, typed })
    }
  }
  const chosen = paths.sort((a, b) => b.value - a.value)[0]
  if (!chosen) return plan
  commitments.set(player, chosen.trait)
  const support = plan.traits.find(trait => trait !== chosen.trait &&
    chosen.typed.some(unit => unit.types.has(trait)))
  const priorities = [...new Set([...chosen.options.map(unit => unit.name),
    ...chosen.bench.map(unit => family(unit.name))])].slice(0, 4)
  return { ...plan, traits: support ? [chosen.trait, support] : [chosen.trait],
    shopPriorities: priorities, verticalTarget: { trait: chosen.trait, tier: chosen.depth } }
}
