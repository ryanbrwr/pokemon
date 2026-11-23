import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { OnItemDroppedEffect } from "../.full-upstream/app/core/effects/effect"
import { ItemEffects } from "../.full-upstream/app/core/effects/items"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { Item, ItemComponents, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { fight } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side } from "../types"
import type { TrainingRoom } from "./room"

export function lateCombatEvaluator(room: TrainingRoom, player: Player) {
  const stage = room.state.stageLevel
  if (stage < 18 || stage in PVEStages || room.getTeamSize(player.board) < 5) return
  const threats = [...room.state.players.values()]
    .filter(enemy => enemy.alive && enemy.id !== player.id && room.getTeamSize(enemy.board) >= 5)
    .sort((a, b) => (player.opponents.get(a.id) ?? 0) - (player.opponents.get(b.id) ?? 0) || b.life - a.life)
    .slice(0, 2).map(captureSide)
  if (!threats.length) return
  const board = captureSide(player)
  const scenario: Scenario = {
    id: "late-combat", label: "", stage, hp: player.life, gold: player.money,
    shop: [], xp: 0, freeRolls: 0, additions: [], player: board, opponent: threats[0],
    original: "", weather: "", rule: room.state.specialGameRule || null, playerWasRed: false
  }
  const samples = threats.flatMap((opponent, i) => [false, true].map(red => ({ opponent, red, seed: stage * 577 + i })))
  const score = (candidate: Side) => {
    try {
      return samples.map(s => fight(scenario, candidate, s.opponent, s.seed, s.red).hpSwing)
    } catch {
      return undefined
    }
  }
  return { board, score }
}

export function testItemHolder(room: TrainingRoom, player: Player, item: Item, holders: Pokemon[]) {
  if (holders.length < 2 || ItemComponents.includes(item) || item in SynergyGivenByItem ||
    (UnholdableItems as readonly Item[]).includes(item) || ItemEffects[item]?.some(effect => effect instanceof OnItemDroppedEffect)) return
  const eligible = holders.slice(0, 3).filter(unit => unit.canHoldItems && unit.evolutionRule.type !== EvolutionRuleType.ITEM &&
    !PassiveEffects[unit.passive]?.some(effect => effect instanceof OnItemDroppedEffect))
  if (eligible[0] !== holders[0] || eligible.length < 2) return
  const evaluate = lateCombatEvaluator(room, player)
  if (!evaluate) return
  const sample = (holder: Pokemon) => evaluate.score({
    ...evaluate.board, units: evaluate.board.units.map(unit => unit.id === holder.id ? { ...unit, items: [...unit.items, item] } : unit)
  })
  const baseline = sample(eligible[0])
  if (!baseline) return
  let result = eligible[0]
  let improvement = 2
  for (const holder of eligible.slice(1)) {
    const alternative = sample(holder)
    if (!alternative) continue
    const deltas = alternative.map((value, i) => value - baseline[i])
    const mean = deltas.reduce((sum, value) => sum + value, 0) / deltas.length
    if (deltas.some(value => value < -2) || mean <= improvement || deltas.filter(value => value > 0).length < Math.ceil(deltas.length / 2)) continue
    improvement = mean
    result = holder
  }
  return result
}
