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
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { Item, ItemComponents, RemovableItems, Scarves, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { applyMove } from "../engine"
import { comparing, nativeLineup, PlanningSims, PRIMARY, recordDecision, SPECULATE, type FightJob } from "./rust-combat"
import { captureSide } from "../replays"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"
import type { OpponentForecast } from "./matchup-forecast"

export type LineupProposal = Readonly<{
  initialGain: number
  confirmationGain: number
  swapCount: number
  positionChangeCount: number
  forecastCoverage: number
  formation?: readonly number[]
}>
// Zero keeps the prepared board. Positive indices are one-based proposal choices.
export type LineupSelector = (proposals: readonly LineupProposal[]) => number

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

function combatSignature(board: Side) {
  return JSON.stringify(board.units.filter(unit => unit.y > 0)
    .sort((a, b) => a.y - b.y || a.x - b.x)
    .map(({ id: _id, ...unit }) => unit))
}

function projectsNativeFormation(board: Side, layout: Layout, player: Player) {
  let projected = board
  for (const swap of layout.swaps) projected = applyMove(projected, { unit: swap.enter, x: swap.x, y: swap.y })
  for (const { id, x, y } of layout.final) {
    const source = projected.units.find(unit => unit.id === id)
    if (!source || !source.y) return false
    if (source.x === x && source.y === y) continue
    const target = projected.units.find(unit => unit.x === x && unit.y === y)
    if (!player.board.get(id)?.canBePlaced || target && !player.board.get(target.id)?.canBeBenched) return false
    projected = applyMove(projected, { unit: id, x, y })
  }
  return projected.units.every((unit, index) => unit.x === layout.board.units[index].x && unit.y === layout.board.units[index].y)
}

function formationDetails(board: Side) {
  const field = board.units.filter(unit => unit.y > 0)
  const columns = field.map(unit => unit.x)
  const carry = field.filter(isRanged).sort((a, b) => b.items.length - a.items.length || strength(b) - strength(a))[0]
  return [
    columns.reduce((sum, x) => sum + x, 0) / (7 * field.length),
    field.filter(unit => unit.y === 3).length / field.length,
    (Math.max(...columns) - Math.min(...columns)) / 7,
    carry ? carry.x / 7 : 0.5,
    carry ? (carry.y - 1) / 2 : 0.5,
  ]
}

type LineupPlan =
  | { kind: "select"; layouts: Layout[]; proposals: LineupProposal[] }
  | { kind: "accept"; chosen: Layout; proposal: LineupProposal }

export function improveCombatLineup(
  room: TrainingRoom, player: Player, scouts: Scouts, mode = 1, forecast?: OpponentForecast[],
  accept?: (proposal: LineupProposal) => boolean, select?: LineupSelector
): boolean {
  let sims: PlanningSims | undefined
  const plan = planCombatLineup(room, player, scouts, mode, forecast, !!select, scenario => sims = new PlanningSims(scenario))
  if (comparing && sims) {
    // Validation: the same decision on the other engine, over the same cached fights.
    const shadow = planCombatLineup(room, player, scouts, mode, forecast, !!select, () => sims!.view(PRIMARY === "rust" ? "ts" : "rust"))
    recordDecision(select ? "lineup-select" : "lineup", lineupPlanSignature(plan), lineupPlanSignature(shadow), sims.touched)
  }
  if (!plan) return false
  let chosen: Layout
  if (plan.kind === "select") {
    // The selector reserves zero for keeping the original lineup.
    const selected = plan.layouts[select!(plan.proposals) - 1]
    if (!selected) return false
    chosen = selected
  } else {
    if (accept && !accept(plan.proposal)) return false
    chosen = plan.chosen
  }

  const client = room.fakeClient(player.id)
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

function lineupPlanSignature(plan: LineupPlan | undefined) {
  const layout = (record: Layout) => record.swaps.map(swap => swap.enter + ">" + swap.leave).join(",") + "@" +
    record.final.map(({ id, x, y }) => id + "/" + x + "/" + y).join(",")
  if (!plan) return "keep"
  return plan.kind === "select" ? "select:" + plan.layouts.map(layout).join(" ; ") : "accept:" + layout(plan.chosen)
}

// Everything up to the decision: pure apart from planning fights, which run on `simsFor(scenario)`.
function planCombatLineup(
  room: TrainingRoom, player: Player, scouts: Scouts, mode: number, forecast: OpponentForecast[] | undefined,
  select: boolean, simsFor: (scenario: Scenario) => PlanningSims
): LineupPlan | undefined {
  const { stageLevel: stage, specialGameRule } = room.state
  const joint = mode >= 2
  if (select && room.state.phase !== GamePhaseState.PICK ||
      stage in PVEStages || stage < (mode === 3 ? 13 : joint ? 17 : 20) ||
      !joint && stage < 24 && player.life > 65) return
  const board = scouts.get(player.id)
  if (!board) return

  const bench = board.units.filter(unit => {
    const live = player.board.get(unit.id)
    return unit.y === 0 && live?.canBePlaced && live.doesCountForTeamSize && ordinaryMove(live)
  }).sort((a, b) => strength(b) - strength(a)).slice(0, 4)
  if (!joint && !bench.length) return
  const field = board.units.filter(unit => {
    const live = player.board.get(unit.id)
    return unit.y > 0 && live?.canBeBenched && live.doesCountForTeamSize && ordinaryMove(live)
  })
  const swaps = bench.flatMap(enter => field.flatMap(leave => {
    const reclaim = reclaimItems(player.board.get(enter.id)!, player.board.get(leave.id)!, specialGameRule ?? null)
    return reclaim ? [{ enter: enter.id, leave: leave.id, x: leave.x, y: leave.y, reclaim }] : []
  }))
  if (!joint && !swaps.length) return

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
  let forecastCoverage = 0
  if (joint) {
    const possible = (forecast ?? []).flatMap(({ player: enemy, ghost, probability }) => {
      const board = scouts.get(enemy.id)
      return board ? [{ board, ghost, probability }] : []
    }).slice(0, 3)
    forecastCoverage = possible.reduce((sum, threat) => sum + threat.probability, 0)
    if (forecastCoverage < 0.6) return
    threats = possible.map(threat => ({ ...threat, probability: threat.probability / forecastCoverage }))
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
  if (!distinct.size || !threats.length) return

  const scenario: Scenario = {
    id: "bench-replacement", label: "", stage, hp: player.life, gold: player.money, shop: [],
    xp: 0, freeRolls: 0, additions: [], player: board, opponent: threats[0].board, original: "", weather: "",
    rule: specialGameRule ?? null, playerWasRed: false
  }
  const sims = simsFor(scenario)
  const initial: Trial[] = (joint ? threats : [threats[0], threats[1] ?? threats[0]])
    .map((threat, index) => ({
      opponent: threat.board, seed: stage * 541 + index * 59 + player.life * 17,
      ghost: threat.ghost, red: !threat.ghost && index % 2 === 1, probability: threat.probability
    }))
  const confirm = initial.map(trial => ({ ...trial, seed: trial.seed + 307, red: !trial.ghost && !trial.red }))
  const swapsLegal = (layout: Layout) => layout.swaps.every(swap =>
    player.board.get(swap.enter)?.positionY === 0 && player.getPokemonAt(swap.x, swap.y)?.id === swap.leave)
  const describe = (layout: Layout, initialGain: number, confirmationGain: number): LineupProposal => {
    const positionChangeCount = layout.final.filter(({ id, x, y }) => {
      const live = player.board.get(id)
      return live && (live.positionX !== x || live.positionY !== y)
    }).length
    return { initialGain, confirmationGain, swapCount: layout.swaps.length, positionChangeCount, forecastCoverage }
  }

  const records = [...distinct.values()]
  type Pick = { index: number; initialGain: number; confirmationGain: number }
  const makePlan = (picks: Pick[]): LineupPlan | undefined => {
    if (!picks.length) return
    const layouts = picks.map(pick => records[pick.index])
    const proposals = picks.map(({ index, initialGain, confirmationGain }) => describe(records[index], initialGain, confirmationGain))
    if (!select) return { kind: "accept", chosen: layouts[0], proposal: proposals[0] }
    const current = formationDetails(board)
    return { kind: "select", layouts, proposals: proposals.map((proposal, i) => ({
      ...proposal, formation: formationDetails(layouts[i].board).map((value, index) => value - current[index])
    })) }
  }

  const native = nativeLineup(() => {
    const signatures = new Map<string, number>()
    if (select) signatures.set(combatSignature(board), 0)
    const layouts = records.map(layout => {
      const legal = swapsLegal(layout) && (!select || projectsNativeFormation(board, layout, player))
      let signature = 0
      if (select && legal) {
        const key = combatSignature(layout.board)
        signature = signatures.get(key) ?? signatures.size
        signatures.set(key, signature)
      }
      // applyMove leaves unit order intact. Reclaiming held items is the only
      // board change besides coordinates, so send each original side just once.
      const changes = layout.board.units.flatMap((unit, i) => {
        const prior = board.units[i]
        return prior.x === unit.x && prior.y === unit.y && prior.items === unit.items ? []
          : [[i, unit.x, unit.y, prior.items === unit.items ? null : unit.items]]
      })
      return { changes, legal, signature }
    })
    return { player: board, stage, life: player.life, rule: scenario.rule, joint, select, layouts,
      trials: initial.map(trial => ({ ...trial, ghost: !!trial.ghost, probability: trial.probability ?? 0 })) }
  })
  if (native) return makePlan(native.proposals)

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
  const jobs = (team: Side, samples: Trial[]): FightJob[] => samples.map(({ opponent, seed, red, ghost }) =>
    [team, opponent, seed, red, "player", joint ? { ghost, life: player.life, tickMs: 16 } : undefined])
  const score = (team: Side, samples: Trial[]): Result[] | undefined => {
    try {
      return jobs(team, samples).map(job => {
        const result = sims.fight(...job)
        const ghost = job[5]?.ghost
        return { margin: (ghost && result.outcome === "win" ? 2 : result.hpSwing) + (result.remaining[0] - result.remaining[1]) * 0.35,
          lethal: result.outcome !== "win" && -result.hpSwing >= player.life,
          outcome: result.outcome === "win" ? 1 : result.outcome === "draw" ? 0 : -1 }
      })
    } catch { return }
  }
  // Every fight of the initial ranking runs, so batch them (a no-op on engine.ts).
  sims.prefetch([board, ...records.map(record => record.board)].flatMap(team => jobs(team, initial)))
  const before = score(board, initial)
  if (!before) return
  const ranked = records.flatMap((record, index) => {
    const result = score(record.board, initial)
    const improvement = result ? weighted(before, result, initial) : -Infinity
    return improvement >= 2.7 ? [{ record, improvement, index }] : []
  }).sort((a, b) => b.improvement - a.improvement)
  const best = ranked[0]
  if (!best) return
  // Confirmation always plays the baseline; without a selector it plays exactly the best record.
  sims.prefetch([board, ...(!select ? [best.record.board] : SPECULATE ? ranked.slice(0, 4).map(({ record }) => record.board) : [])]
    .flatMap(team => jobs(team, confirm)))
  const baseline = score(board, confirm)
  if (!baseline) return
  const confirmedGain = (layout: Layout) => {
    const checked = score(layout.board, confirm)
    return checked ? weighted(baseline, checked, confirm) : -Infinity
  }
  if (select) {
    const signatures = new Set([combatSignature(board)])
    const picks: Pick[] = []
    let confirmations = 0
    for (const { record, improvement, index } of ranked) {
      if (!swapsLegal(record)) continue
      const signature = combatSignature(record.board)
      if (signatures.has(signature)) continue
      // Replay the native move order on the snapshot to verify the fitted formation.
      if (!projectsNativeFormation(board, record, player)) continue
      signatures.add(signature)
      confirmations++
      const gain = confirmedGain(record)
      if (gain >= 1.5) {
        picks.push({ index, initialGain: improvement, confirmationGain: gain })
      }
      if (picks.length === 2 || confirmations === 4) break
    }
    return makePlan(picks)
  }
  const chosen = best.record
  const gain = confirmedGain(chosen)
  if (gain < 1.5 || !swapsLegal(chosen)) return
  return makePlan([{ index: best.index, initialGain: best.improvement, confirmationGain: gain }])
}
