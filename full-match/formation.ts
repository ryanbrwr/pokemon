import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { captureSide } from "../replays"
import { applyMove } from "../engine"
import { comparing, nativeFormation, PlanningSims, PRIMARY, recordDecision, type FightJob } from "./rust-combat"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"
import { lateCombatEvaluator } from "./late-combat"
import { cachedFormation } from "./formation-cache"

function searchBench(room: TrainingRoom, player: Player) {
  const evaluate = lateCombatEvaluator(room, player)
  if (!evaluate) return
  const { board, score } = evaluate
  const baseline = score(board)
  if (!baseline) return

  const strength = (unit: Unit) => (unit.stats?.maxHP ?? 0) / 24 +
    (unit.stars ?? 1) * 5 + unit.items.length * 6 + (unit.stats?.atk ?? 0) / 3
  const incoming = board.units.filter(unit => {
    const pokemon = player.board.get(unit.id)
    return unit.y === 0 && pokemon?.canBePlaced && pokemon.doesCountForTeamSize
  }).sort((a, b) => strength(b) - strength(a)).slice(0, 3)
  const outgoing = board.units.filter(unit => {
    const pokemon = player.board.get(unit.id)
    return unit.y > 0 && pokemon?.canBeBenched && pokemon.doesCountForTeamSize && unit.items.length === 0
  }).sort((a, b) => strength(a) - strength(b))
  const ranged = (unit: Unit) => (unit.stats?.range ?? 1) > 1
  const swaps = incoming.flatMap(enter => outgoing.filter(exit =>
    ranged(exit) === ranged(enter) && strength(enter) + 8 >= strength(exit))
    .slice(0, 2).map(exit => ({ enter, exit })))
  if (!swaps.length) return

  const riskingElimination = player.life <= Math.ceil(room.state.stageLevel / 2) + room.getTeamSize(player.board)
  const value = (outcomes: number[]) => {
    const middle = outcomes.reduce((total, outcome) => total + outcome, 0) / outcomes.length
    const knockouts = outcomes.filter(outcome => -outcome >= player.life).length
    return riskingElimination ? middle - 12 * knockouts / outcomes.length : middle
  }
  const baselineValue = value(baseline)
  const apply = (side: Side, swap: typeof swaps[number]) =>
    applyMove(side, { unit: swap.enter.id, x: swap.exit.x, y: swap.exit.y })
  const singles = swaps.flatMap(swap => {
    const next = apply(board, swap)
    const outcomes = score(next)
    return outcomes ? [{ swap, next, value: value(outcomes) }] : []
  }).sort((a, b) => b.value - a.value)
  if (!singles.length) return

  const first = singles[0]
  let bestSwaps = [first.swap]
  let bestValue = first.value
  for (const second of singles.filter(candidate => candidate.swap.enter.id !== first.swap.enter.id &&
    candidate.swap.exit.id !== first.swap.exit.id).slice(0, 2)) {
    const outcomes = score(apply(first.next, second.swap))
    if (!outcomes) continue
    const paired = value(outcomes)
    if (paired > bestValue + 1) {
      bestSwaps = [first.swap, second.swap]
      bestValue = paired
    }
  }
  if (bestValue < baselineValue + 3) return

  const client = room.fakeClient(player.id)
  for (const { enter, exit } of bestSwaps) {
    room.move(client, enter.id, exit.x, exit.y)
    if (player.board.get(enter.id)?.positionY === 0) break
  }
}

export function improveFormation(room: TrainingRoom, player: Player, depth = 0) {
  if (depth === 4) return searchBench(room, player)
  let sims: PlanningSims | undefined
  const choice = chooseFormation(room, player, depth, scenario => sims = new PlanningSims(scenario))
  if (comparing && sims) {
    // Validation: the same decision on the other engine, over the same cached fights.
    const shadow = chooseFormation(room, player, depth, () => sims!.view(PRIMARY === "rust" ? "ts" : "rust"))
    const signature = (chosen?: { best: Side; side: Side }) => !chosen || chosen.best === chosen.side ? "keep"
      : chosen.best.units.filter(unit => unit.y > 0).map(unit => unit.id + "/" + unit.x + "/" + unit.y).sort().join(",")
    recordDecision("formation-" + Math.min(depth, 2), signature(choice), signature(shadow), sims.touched)
  }
  if (!choice) return
  const { best, side } = choice
  if (best === side) return
  const client = room.fakeClient(player.id)
  const entering = best.units.find(unit => unit.y > 0 && player.board.get(unit.id)?.positionY === 0)
  const outgoing = best.units.find(unit => unit.y === 0 && (player.board.get(unit.id)?.positionY ?? 0) > 0)
  if (entering && outgoing) {
    const position = player.board.get(outgoing.id)!
    room.move(client, entering.id, position.positionX, position.positionY)
    if (player.board.get(entering.id)?.positionY === 0) return
  }
  for (const desired of best.units.filter(unit => unit.y > 0)) {
    const actual = player.board.get(desired.id)
    if (actual && (actual.positionX !== desired.x || actual.positionY !== desired.y)) {
      room.move(client, desired.id, desired.x, desired.y)
    }
  }
}

// The decision: pure apart from planning fights, which run on `simsFor(scenario)`.
function chooseFormation(room: TrainingRoom, player: Player, depth: number, simsFor: (scenario: Scenario) => PlanningSims) {
  const stage = room.state.stageLevel
  if (stage < 10 || room.getTeamSize(player.board) < 4) return
  const side = captureSide(player)
  const enemies = [...room.state.players.values()].filter(p => p.alive && p.id !== player.id && room.getTeamSize(p.board) >= 4)
  const lateScouting = depth >= 3 && stage >= 19
  if (!enemies.length || (!lateScouting && enemies.length < 2)) return
  enemies.sort((a, b) => (player.opponents.get(a.id) ?? 0) - (player.opponents.get(b.id) ?? 0) || b.life - a.life)
  const threats = enemies.slice(0, 2).map(captureSide)
  const samples = lateScouting ? threats.flatMap((opponent, index) => [
    { opponent, seed: stage * 83 + index, red: false },
    { opponent, seed: stage * 83 + index + 233, red: true }
  ]) : threats.map((opponent, index) => ({ opponent, seed: stage * 83 + index, red: index === 1 }))
  const scenario: Scenario = {
    id: "formation", label: "", stage, hp: player.life, gold: player.money, shop: [], xp: 0, freeRolls: 0, additions: [],
    player: side, opponent: threats[0], original: "", weather: "", rule: room.state.specialGameRule || null, playerWasRed: false
  }
  const sims = simsFor(scenario)
  const layouts: { offset: number; mirror: boolean }[] = [
    { offset: 0, mirror: false }, { offset: 0, mirror: true },
    { offset: -1, mirror: false }, { offset: 1, mirror: false }
  ]
  const coordinate = (x: number, layout: typeof layouts[number]) =>
    ((layout.mirror ? 7 - x : x) + layout.offset + 8) % 8
  const remap = (layout: typeof layouts[number]): Side => ({
    ...side, units: side.units.map(p => p.y > 0 ? { ...p, x: coordinate(p.x, layout) } : p)
  })
  const jobs = (candidate: Side): FightJob[] => samples.map(sample => [candidate, sample.opponent, sample.seed, sample.red])
  // Batches the fights of candidates that are all evaluated in order (a no-op on engine.ts).
  const prefetch = (candidates: Side[]) => sims.prefetch(candidates.flatMap(jobs))
  const ev = (candidate: Side) => jobs(candidate).reduce((sum, job) =>
    sum + sims.fight(...job).hpSwing, 0) / samples.length

  let value = -Infinity
  const winner = cachedFormation(scenario, threats, depth, () => {
    if (depth === 0) {
      const native = nativeFormation(scenario, threats)
      if (native !== undefined) return native
    }
    const remapped = layouts.map((layout, index) => index ? remap(layout) : side)
    prefetch(remapped)
    let best = 0
    value = ev(side)
    for (let index = 1; index < layouts.length; index++) {
      const score = ev(remapped[index])
      if (score >= value + 2) {
        best = index
        value = score
      }
    }
    return best
  })
  let best = winner === 0 ? side : remap(layouts[winner])

  if (depth && stage >= 13) {
    let scoreToBeat = value
    const consider = (candidate: Side) => {
      const score = ev(candidate)
      if (score >= scoreToBeat + 2) {
        best = candidate
        scoreToBeat = score
      }
    }
    const field = best.units.filter(unit => unit.y > 0)
    // Evaluate grouped flanks and moving a carry independently of the frontline.
    const columns = [...new Set(field.map(unit => unit.x))].sort((a, b) => a - b)
    const selection = best
    const candidates: Side[] = []
    for (const right of [false, true]) {
      candidates.push({
        ...selection,
        units: selection.units.map(unit => unit.y === 0 ? unit : {
          ...unit, x: right ? 7 - columns.indexOf(unit.x) : columns.indexOf(unit.x)
        })
      })
    }
    const carry = field.filter(unit => (unit.stats?.range ?? 1) > 1)
      .sort((a, b) => b.items.length - a.items.length)[0]
    if (carry) {
      for (const x of [0, 7]) if (x !== carry.x) candidates.push(applyMove(selection, { unit: carry.id, x, y: 1 }))
    }
    prefetch(candidates)
    candidates.forEach(consider)
    if (depth > 1) {
      const strength = (unit: Unit) => (unit.stats?.maxHP ?? 0) / 22 + (unit.stars ?? 1) * 5 + unit.items.length * 6
      const bench = best.units.filter(unit => unit.y === 0 && player.board.get(unit.id)?.canBePlaced
        && player.board.get(unit.id)?.doesCountForTeamSize).sort((a, b) => strength(b) - strength(a)).slice(0, 2)
      const lineup = best
      const swaps: Side[] = []
      for (const unit of bench) {
        const swap = lineup.units.filter(other => other.y > 0 && player.board.get(other.id)?.canBeBenched
          && ((other.stats?.range ?? 1) > 1) === ((unit.stats?.range ?? 1) > 1))
          .sort((a, b) => strength(a) - strength(b))[0]
        if (swap && strength(unit) + 6 >= strength(swap)) {
          swaps.push(applyMove(lineup, { unit: unit.id, x: swap.x, y: swap.y }))
        }
      }
      prefetch(swaps)
      swaps.forEach(consider)
    }
  }
  return { best, side }
}
