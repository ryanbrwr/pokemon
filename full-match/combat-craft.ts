import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { OnItemDroppedEffect } from "../.full-upstream/app/core/effects/effect"
import { ItemEffects } from "../.full-upstream/app/core/effects/items"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { ItemComponents, Item, Scarves } from "../.full-upstream/app/types/enum/Item"
import { fight } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side } from "../types"
import type { TrainingRoom } from "./room"

type CraftOption = {
  recipe: { result: Item }
  holder: { unit: Pokemon }
  loose: readonly Item[]
  held?: Item
  score: number
  planValue?: number
}
type Sample = { opponent: Side; seed: number; red: boolean }
type Prediction = { margin: number; eliminated: boolean; result: number }

function project(board: Side, option: CraftOption): Side | undefined {
  const holder = option.holder.unit
  const item = option.recipe.result
  const unit = board.units.find(unit => unit.id === holder.id && unit.y > 0)
  // Redirected drops, equipment evolutions and Normal's scarves change live state
  // outside the combat board. Leave their handling to the normal craft planner.
  if (!unit || !holder.canHoldItems || unit.items.includes(item)
    || holder.evolutionRule.type === EvolutionRuleType.ITEM || Scarves.includes(item)
    || ItemEffects[item]?.some(effect => effect instanceof OnItemDroppedEffect)
    || PassiveEffects[holder.passive]?.some(effect => effect instanceof OnItemDroppedEffect)
    || option.loose.some(part => ItemEffects[part]?.some(effect => effect instanceof OnItemDroppedEffect))) return

  const carried = [...unit.items]
  if (option.held) {
    const component = carried.findIndex(part => ItemComponents.includes(part as Item))
    if (component === -1 || carried[component] !== option.held) return
    carried.splice(component, 1)
  }
  if (carried.length >= 3) return

  const inventory = [...board.items]
  for (const part of option.loose) {
    const index = inventory.indexOf(part)
    if (index === -1) return
    inventory.splice(index, 1)
  }
  return {
    ...board, items: inventory,
    units: board.units.map(existing => existing.id === unit.id
      ? { ...existing, items: [...carried, item] } : existing)
  }
}

function acceptable(reference: Prediction[], candidate: Prediction[], minGain: number) {
  if (candidate.some((outcome, i) => outcome.eliminated && !reference[i].eliminated)) return false
  if (candidate.some((outcome, i) => outcome.result < reference[i].result)) return false
  return meanGain(reference, candidate) >= minGain
}

function meanGain(reference: Prediction[], candidate: Prediction[]) {
  return candidate.reduce((sum, outcome, i) =>
    sum + outcome.margin - reference[i].margin + (reference[i].eliminated && !outcome.eliminated ? 8 : 0), 0) / candidate.length
}

/**
 * Test complete legal craft choices using the same matchups, random seeds and
 * sides. Confirm a possible override in a second matched pair before spending.
 */
export function chooseCombatCraft<T extends CraftOption>(
  room: TrainingRoom, player: Player, options: readonly T[]
): T | undefined {
  const stage = room.state.stageLevel
  const [preferred] = options
  if (!preferred || options.length < 2 || stage < 20 || stage in PVEStages
    || (stage < 24 && player.life > 56) || room.getTeamSize(player.board) < 5) return

  const board = captureSide(player)
  const baseline = project(board, preferred)
  if (!baseline) return

  const score = (option: CraftOption) => option.planValue ?? option.score
  const optional = new Set<string>()
  const alternatives = options.slice(1).flatMap(option => {
    const key = option.recipe.result + "/" + option.holder.unit.id + "/" + (option.held ?? "")
    if (optional.has(key) || score(option) < score(preferred) - 2.8) return []
    optional.add(key)
    const projection = project(board, option)
    return projection ? [{ option, board: projection }] : []
  })
  // Compare a different recipe as well as the next strongest eligible plan.
  const shortlist = alternatives.slice(0, 1)
  const other = alternatives.slice(1).find(({ option }) =>
    option.recipe.result !== shortlist[0]?.option.recipe.result) ?? alternatives[1]
  if (other) shortlist.push(other)
  if (!shortlist.length) return

  const threats = [...room.state.players.values()]
    .filter(enemy => enemy.id !== player.id && enemy.alive && room.getTeamSize(enemy.board) >= 5)
    .sort((a, b) => (player.opponents.get(a.id) ?? 0) - (player.opponents.get(b.id) ?? 0) || b.life - a.life)
    .slice(0, 2).map(captureSide)
  if (!threats.length) return

  const initialSeed = stage * 347 + player.money * 11
  const scout: Sample[] = [0, 1].map(i => ({
    opponent: threats[i] ?? threats[0], seed: initialSeed + i * 13, red: i === 1
  }))
  const confirm = scout.map(sample => ({ ...sample, seed: sample.seed + 503, red: !sample.red }))
  const scenario: Scenario = {
    id: "combat-craft", label: "Late craft estimate", stage, hp: player.life, gold: player.money, shop: [],
    xp: 0, freeRolls: 0, additions: [], player: board, opponent: threats[0], original: "", weather: "",
    rule: room.state.specialGameRule ?? null, playerWasRed: false
  }
  const evaluate = (team: Side, samples: Sample[]): Prediction[] | undefined => {
    try {
      return samples.map(({ opponent, seed, red }) => {
        const fightResult = fight(scenario, team, opponent, seed, red)
        const [own, enemy] = fightResult.remaining
        return {
          margin: fightResult.hpSwing + (own - enemy) * 0.3,
          eliminated: fightResult.outcome !== "win" && -fightResult.hpSwing >= player.life,
          result: fightResult.outcome === "win" ? 1 : fightResult.outcome === "draw" ? 0 : -1
        }
      })
    } catch {
      return
    }
  }
  const before = evaluate(baseline, scout)
  if (!before) return
  const ranked = shortlist.flatMap(candidate => {
    const outcomes = evaluate(candidate.board, scout)
    return outcomes && acceptable(before, outcomes, 2.2)
      ? [{ ...candidate, gain: meanGain(before, outcomes) }] : []
  }).sort((a, b) => b.gain - a.gain)
  const best = ranked[0]
  if (!best) return

  const checkBaseline = evaluate(baseline, confirm)
  const checkBest = evaluate(best.board, confirm)
  if (checkBaseline && checkBest && acceptable(checkBaseline, checkBest, 1.5)) return best.option
}
