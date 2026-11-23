import { ItemStats, SynergyTiersThresholds } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { Rarity, Stat } from "../.full-upstream/app/types/enum/Game"
import { Item, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"
import type { Synergy } from "../.full-upstream/app/types/enum/Synergy"

const traitByItem: Partial<Record<Item, Synergy>> = SynergyGivenByItem

export function chooseTraitRewardHolder(
  player: Player, item: Item, rule: SpecialGameRule | null, preferredTraits: readonly Synergy[]
) {
  const trait = traitByItem[item]
  if (!trait || (UnholdableItems as readonly Item[]).includes(item)) return
  const current = player.synergies.get(trait) ?? 0
  const next = SynergyTiersThresholds[trait].find(tier => tier > current)
  // Save an emblem when its benefit needs several more units. A nearly active
  // planned tier can be secured on a durable holder while finding the last unit.
  if (next === undefined || (next > current + 1 && !(next === current + 2 && preferredTraits.includes(trait)))) return

  const board = [...player.board.values()].filter(unit => unit.positionY > 0)
  const existingFamilies = new Set(board.filter(unit => unit.types.has(trait))
    .map(unit => PkmFamily[unit.name] ?? unit.name))
  const stats = ItemStats[item] ?? {}
  const defense = (stats[Stat.DEF] ?? 0) + (stats[Stat.SPE_DEF] ?? 0) + (stats[Stat.HP] ?? 0) / 10
  const offense = (stats[Stat.ATK] ?? 0) + (stats[Stat.AP] ?? 0) / 2 + (stats[Stat.SPEED] ?? 0) / 2
  return board.filter(unit =>
    unit.canHoldItems && unit.items.size < 3 && !unit.items.has(item) && !unit.types.has(trait) &&
    (rule === SpecialGameRule.FAMILY_OUTING || !existingFamilies.has(PkmFamily[unit.name] ?? unit.name))
  ).map(unit => {
    const countedTraits = [...unit.types].filter(type => {
      const count = player.synergies.get(type) ?? 0
      return count > 0 && (SynergyTiersThresholds[type]?.includes(count) ?? false)
    }).length
    const reliable = unit.stars * 2 + countedTraits * 1.5 + unit.maxHP / 150 + (unit.rarity === Rarity.LEGENDARY ? 4 : 0)
    const roleFit = (unit.range <= 1 ? defense : offense) / 10
    // Two completed carry items usually reserve the third slot for that carry.
    const carrySlotCost = unit.items.size === 2 ? unit.range > 1 ? 4 : 2 : 0
    return { unit, value: reliable + roleFit - carrySlotCost }
  }).sort((a, b) => b.value - a.value)[0]?.unit
}
