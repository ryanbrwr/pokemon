import { SetSchema } from "../.full-upstream/node_modules/@colyseus/schema"
import { SynergyTiersThresholds } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { computeSynergies } from "../.full-upstream/app/models/colyseus-models/synergies"
import { OnChangePositionEffect, OnItemDroppedEffect, OnSpotlightChangeEffect } from "../.full-upstream/app/core/effects/effect"
import { ItemEffects } from "../.full-upstream/app/core/effects/items"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import type { IPokemon } from "../.full-upstream/app/types"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { Ability } from "../.full-upstream/app/types/enum/Ability"
import { Item, ItemComponents, RemovableItems, Scarves, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { applyMove, fight } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"
import type { OpponentForecast } from "./matchup-forecast"

type Reclaim = { item: Item; to: string }
type Swap = { enter: string; leave: string; x: number; y: number; reclaim: Reclaim[] }
type Layout = { swaps: Swap[]; final: { id: string; x: number; y: number }[]; board: Side; estimate: number }
type Trial = { opponent: Side; seed: number; red: boolean; ghost?: boolean; probability?: number }
type Result = { margin: number; lethal: boolean; outcome: number }
type Scouts = ReadonlyMap<string, Side>

const isRanged = (unit: Unit) => (unit.stats?.range ?? 1) > 1
const unsafeMoves = new Set([Pkm.DITTO, Pkm.MELTAN, Pkm.MANTYKE, Pkm.REMORAID])
const strength = (unit: Unit) => (unit.stats?.maxHP ?? 0) / 29 + (unit.stars ?? 1) * 4 + (unit.stats?.atk ?? 0) / 3.2
  + ((unit.stats?.def ?? 0) + (unit.stats?.speDef ?? 0)) / 8 + unit.items.length * 4

function ordinaryMove(unit: Pokemon) {
  return !unsafeMoves.has(unit.name) && unit.evolutionRule.type !== EvolutionRuleType.PLACEMENT &&
    !PassiveEffects[unit.passive]?.some(effect => effect instanceof OnChangePositionEffect || effect instanceof OnSpotlightChangeEffect)
}

function reclaimItems(incoming: Pokemon, outgoing: Pokemon, rule: SpecialGameRule | null): Reclaim[] | undefined {
  if (outgoing.tm && outgoing.tm !== Ability.DEFAULT) return
  const held = [...outgoing.items]
  if (!held.length) return []
  if (!incoming.canHoldItems || incoming.items.size + held.length > 3
    || incoming.evolutionRule.type === EvolutionRuleType.ITEM
    || PassiveEffects[incoming.passive]?.some(effect => effect instanceof OnItemDroppedEffect)) return
  for (const item of held) {
    const released = RemovableItems.includes(item) || rule === SpecialGameRule.SLAMINGO && item !== Item.RARE_CANDY
    if (!released || incoming.items.has(item) || ItemComponents.includes(item) || Scarves.includes(item) || item in SynergyGivenByItem
      || (UnholdableItems as readonly Item[]).includes(item)
      || ItemEffects[item]?.some(effect => effect instanceof OnItemDroppedEffect)) return
  }
  return held.map(item => ({ item, to: incoming.id }))
}

function evaluateTraits(team: Unit[], player: Player) {
  const previews = team.map(unit => {
    const live = player.board.get(unit.id)!
    return {
      name: live.name, index: live.index, passive: live.passive, positionY: unit.y,
      types: new SetSchema([...live.types]), items: new SetSchema(unit.items as Item[])
    } as IPokemon
  })
  let value = 0
  let equipment = ""
  for (const [trait, count] of computeSynergies(previews, player.bonusSynergies, player.specialGameRule)) {
    const levels = SynergyTiersThresholds[trait].filter(threshold => count >= threshold).length
    if (levels) value += levels * (trait === Synergy.BABY ? 1 : 3.7) + Math.max(0, levels - 1) * 2
    if (trait === Synergy.ARTIFICIAL || trait === Synergy.NORMAL) equipment += trait + levels
  }
  return { value, equipment }
}

function planLayout(base: Side, swaps: Swap[], player: Player, equipment: string): Layout | undefined {
  let board = base
  for (const [index, swap] of swaps.entries()) {
    board = applyMove(board, { unit: swap.enter, x: swap.x, y: swap.y })
    // Live commands can remove Normal/Artificial equipment between moves.
    if (index + 1 < swaps.length && evaluateTraits(board.units.filter(unit => unit.y > 0), player).equipment !== equipment) return
  }
  // Return the exact held items the real bench operation would release, then
  // model their replacement team. Never sell a Pokémon to enforce a forecast.
  for (const { enter, leave, reclaim } of swaps) {
    if (reclaim.length) board = {
      ...board, units: board.units.map(unit => unit.id === leave ? { ...unit, items: [] }
        : unit.id === enter ? { ...unit, items: unit.items.concat(reclaim.map(transfer => transfer.item)) } : unit)
    }
  }
  for (const swap of swaps) {
    const entering = board.units.find(unit => unit.id === swap.enter)!
    const row = isRanged(entering) ? 1 : 3
    if (entering.y === row) continue
    const nearest = [0, 1, 2, 3, 4, 5, 6, 7]
      .sort((a, b) => Math.abs(a - entering.x) - Math.abs(b - entering.x))
      .find(x => !board.units.some(unit => unit.x === x && unit.y === row))
    if (nearest !== undefined) board = applyMove(board, { unit: entering.id, x: nearest, y: row })
  }
  const field = board.units.filter(unit => unit.y > 0)
  const tanks = field.filter(unit => !isRanged(unit))
  const damage = field.filter(isRanged)
  const balance = -Math.max(0, 2 - tanks.length) * 3 - Math.max(0, 2 - damage.length) * 3
  const traits = evaluateTraits(field, player)
  if (traits.equipment !== equipment) return
  const estimate = field.reduce((sum, unit) => sum + strength(unit), 0) + traits.value + balance
  const final = swaps.map(({ enter }) => {
    const unit = board.units.find(unit => unit.id === enter)!
    return { id: unit.id, x: unit.x, y: unit.y }
  })
  return { swaps, final, board, estimate }
}

function margin(reference: Result[], alternative: Result[]) {
  const losesLife = alternative.some((outcome, i) => outcome.lethal && !reference[i].lethal)
  if (losesLife) return -Infinity
  const worseOutcomes = alternative.reduce((sum, outcome, i) => sum + outcome.outcome - reference[i].outcome, 0)
  if (worseOutcomes < 0) return -Infinity
  return alternative.reduce((sum, outcome, i) =>
    sum + outcome.margin - reference[i].margin + (reference[i].lethal && !outcome.lethal ? 9 : 0), 0) / alternative.length
}

export function freezeLineupScouts(room: TrainingRoom): Scouts {
  return new Map([...room.state.players.values()].filter(player => player.alive && room.getTeamSize(player.board) >= 5)
    .map(player => [player.id, captureSide(player)]))
}

function alternateFormations(layout: Layout, player: Player): Layout[] {
  const field = layout.board.units.filter(unit => unit.y > 0)
  const fixed = new Set(field.filter(unit => {
    const live = player.board.get(unit.id)!
    return !live.canBePlaced || !live.canBeBenched || !ordinaryMove(live)
  }).map(unit => unit.id))
  const withBoard = (board: Side): Layout => ({
    ...layout, board, final: board.units.filter(unit => unit.y > 0 && !fixed.has(unit.id))
  })
  const options: Layout[] = []
  if (!fixed.size) {
    const min = Math.min(...field.map(unit => unit.x))
    const max = Math.max(...field.map(unit => unit.x))
    for (const offset of [-min, 7 - max, -1, 1]) {
      if (offset === 0 || min + offset < 0 || max + offset > 7) continue
      options.push(withBoard({ ...layout.board, units: layout.board.units.map(unit =>
        unit.y ? { ...unit, x: unit.x + offset } : unit) }))
    }
    options.push(withBoard({ ...layout.board, units: layout.board.units.map(unit =>
      unit.y ? { ...unit, x: 7 - unit.x } : unit) }))
  }
  const carries = field.filter(unit => isRanged(unit) && !fixed.has(unit.id))
    .sort((a, b) => b.items.length - a.items.length || strength(b) - strength(a))
  const carry = carries[0]
  if (carry) for (const x of [0, 3, 4, 7]) {
    const target = field.find(unit => unit.x === x && unit.y === 1)
    if (target?.id === carry.id || target && fixed.has(target.id)) continue
    options.push(withBoard(applyMove(layout.board, { unit: carry.id, x, y: 1 })))
  }
  return options
}

export function improveCombatLineup(
  room: TrainingRoom, player: Player, scouts: Scouts, mode = 1, forecast?: OpponentForecast[]
): boolean {
  const { stageLevel: stage, specialGameRule } = room.state
  const joint = mode >= 2
  if (stage in PVEStages || stage < (mode === 3 ? 13 : joint ? 17 : 20) ||
      !joint && stage < 24 && player.life > 65) return false
  const board = scouts.get(player.id)
  if (!board) return false

  const bench = board.units.filter(unit => {
    const live = player.board.get(unit.id)
    return unit.y === 0 && live?.canBePlaced && live.doesCountForTeamSize && ordinaryMove(live)
  }).sort((a, b) => strength(b) - strength(a)).slice(0, 4)
  if (!joint && !bench.length) return false
  const field = board.units.filter(unit => {
    const live = player.board.get(unit.id)
    return unit.y > 0 && live?.canBeBenched && live.doesCountForTeamSize && ordinaryMove(live)
  })
  const swaps = bench.flatMap(enter => field.flatMap(leave => {
    const reclaim = reclaimItems(player.board.get(enter.id)!, player.board.get(leave.id)!, specialGameRule ?? null)
    return reclaim ? [{ enter: enter.id, leave: leave.id, x: leave.x, y: leave.y, reclaim }] : []
  }))
  if (!joint && !swaps.length) return false

  const equipment = evaluateTraits(board.units.filter(unit => unit.y > 0), player).equipment
  const base = planLayout(board, [], player, equipment)!
  const singles = swaps.flatMap(swap => planLayout(board, [swap], player, equipment) ?? [])
    .sort((a, b) => b.estimate - a.estimate)
  const shortlist = singles.slice(0, 6)
  for (const unit of bench) {
    const best = singles.find(layout => layout.swaps[0].enter === unit.id)
    if (best && !shortlist.includes(best)) shortlist.push(best)
  }
  const paired = shortlist.flatMap((first, i) => shortlist.slice(i + 1).flatMap(second => {
    const [a] = first.swaps
    const [b] = second.swaps
    return a.enter !== b.enter && a.leave !== b.leave ? planLayout(board, [a, b], player, equipment) ?? [] : []
  })).sort((a, b) => b.estimate - a.estimate)

  const distinct = new Map<string, Layout>()
  for (const layout of [singles[0], paired[0], singles[1], paired[1]]) {
    if (!layout || layout.estimate < base.estimate - (layout.swaps.length === 1 ? 6 : 4)) continue
    const signature = layout.swaps.map(swap => swap.enter + "/" + swap.leave).sort().join(",")
    distinct.set(signature, layout)
  }
  let threats: { board: Side; ghost: boolean; probability: number }[]
  if (joint) {
    const possible = (forecast ?? []).flatMap(({ player: enemy, ghost, probability }) => {
      const board = scouts.get(enemy.id)
      return board ? [{ board, ghost, probability }] : []
    }).slice(0, 3)
    const covered = possible.reduce((sum, threat) => sum + threat.probability, 0)
    if (covered < 0.6) return false
    threats = possible.map(threat => ({ ...threat, probability: threat.probability / covered }))
    for (const alternative of [base, singles[0], paired[0]].filter(Boolean)) {
      const variants = alternateFormations(alternative, player)
      for (const layout of alternative === base ? variants : variants.slice(0, 3)) {
        const signature = layout.board.units.filter(unit => unit.y > 0).map(unit => unit.id + "/" + unit.x + "/" + unit.y).join(",")
        distinct.set(signature, layout)
      }
    }
  } else {
    threats = [...room.state.players.values()].filter(enemy => enemy.id !== player.id && scouts.has(enemy.id))
      .sort((a, b) => (player.opponents.get(a.id) ?? 0) - (player.opponents.get(b.id) ?? 0) || b.life - a.life)
      .slice(0, 2).map(enemy => ({ board: scouts.get(enemy.id)!, ghost: false, probability: 0.5 }))
  }
  if (!distinct.size || !threats.length) return false

  const scenario: Scenario = {
    id: "bench-replacement", label: "", stage, hp: player.life, gold: player.money, shop: [],
    xp: 0, freeRolls: 0, additions: [], player: board, opponent: threats[0].board, original: "", weather: "",
    rule: specialGameRule ?? null, playerWasRed: false
  }
  const initial: Trial[] = (joint ? threats : [threats[0], threats[1] ?? threats[0]])
    .map((threat, index) => ({
      opponent: threat.board, seed: stage * 541 + index * 59 + player.life * 17,
      ghost: threat.ghost, red: !threat.ghost && index % 2 === 1, probability: threat.probability
    }))
  const confirm = initial.map(trial => ({ ...trial, seed: trial.seed + 307, red: !trial.ghost && !trial.red }))
  const weighted = (reference: Result[], candidate: Result[], samples: Trial[]) => {
    if (!joint) return margin(reference, candidate)
    let gain = 0, knockouts = 0
    for (const [i, result] of candidate.entries()) {
      const before = reference[i]
      const weight = samples[i].probability ?? 0
      knockouts += weight * (Number(result.lethal) - Number(before.lethal))
      gain += weight * (result.margin - before.margin + (result.outcome - before.outcome) * 1.2)
    }
    return knockouts > 0.05 ? -Infinity : gain - 18 * knockouts
  }
  const score = (team: Side, samples: Trial[]): Result[] | undefined => {
    try {
      return samples.map(({ opponent, seed, red, ghost }) => {
        const result = fight(scenario, team, opponent, seed, red, "player",
          joint ? { ghost, life: player.life, tickMs: 16 } : undefined)
        return { margin: (ghost && result.outcome === "win" ? 2 : result.hpSwing) + (result.remaining[0] - result.remaining[1]) * 0.35,
          lethal: result.outcome !== "win" && -result.hpSwing >= player.life,
          outcome: result.outcome === "win" ? 1 : result.outcome === "draw" ? 0 : -1 }
      })
    } catch { return }
  }
  const before = score(board, initial)
  if (!before) return false
  const ranked = [...distinct.values()].flatMap(record => {
    const result = score(record.board, initial)
    const improvement = result ? weighted(before, result, initial) : -Infinity
    return improvement >= 2.7 ? [{ record, improvement }] : []
  }).sort((a, b) => b.improvement - a.improvement)
  const chosen = ranked[0]?.record
  if (!chosen) return false
  const baseline = score(board, confirm)
  const checked = score(chosen.board, confirm)
  if (!baseline || !checked || weighted(baseline, checked, confirm) < 1.5) return false

  const client = room.fakeClient(player.id)
  for (const swap of chosen.swaps) {
    if (player.board.get(swap.enter)?.positionY !== 0 || player.getPokemonAt(swap.x, swap.y)?.id !== swap.leave) return false
  }
  for (const swap of chosen.swaps) {
    room.move(client, swap.enter, swap.x, swap.y)
    if (player.board.get(swap.enter)?.positionY === 0) return false
  }
  for (const desired of chosen.final) {
    const live = player.board.get(desired.id)
    if (live && (live.positionX !== desired.x || live.positionY !== desired.y)) room.move(client, live.id, desired.x, desired.y)
  }
  for (const transfer of chosen.swaps.flatMap(swap => swap.reclaim)) {
    const holder = player.board.get(transfer.to)
    if (holder && holder.positionY > 0 && player.items.includes(transfer.item)) room.equip(client, transfer.item, holder.positionX, holder.positionY)
  }
  return true
}
