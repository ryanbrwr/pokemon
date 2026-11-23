import { fight } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"

export function createCoachProbe(room: TrainingRoom, simulate: boolean) {
  const state = room.state
  const me = state.players.get(room.humanId)!
  const knownBoards = room.opponents().filter(player => room.getTeamSize(player.board) > 0)
    .sort((a, b) => (me.opponents.get(a.id) ?? 0) - (me.opponents.get(b.id) ?? 0) || b.life - a.life)
    .map(player => {
      const captured = captureSide(player)
      return { ...captured, items: [], units: captured.units.filter(unit => unit.y > 0) }
    })
  const opponents = knownBoards.slice(0, 3)
  const side = captureSide(me)
  const scenario: Scenario = {
    id: "coach", label: "Current board comparison", stage: state.stageLevel,
    hp: me.life, gold: me.money, shop: [...me.shop], xp: me.experienceManager.experience,
    freeRolls: me.shopFreeRolls, additions: [...state.additionalPokemons], player: side,
    opponent: opponents[0] ?? { name: "", units: [], items: [] }, original: "", weather: "",
    rule: state.specialGameRule || null, playerWasRed: false
  }

  const seed = state.stageLevel * 577
  const samples = (lineup: Side) => opponents.flatMap((opponent, index) =>
    [false, true].map(red => fight(scenario, lineup, opponent, seed + index, red).hpSwing))
  let baseline: number[] | undefined
  if (simulate && state.stageLevel >= 4 && room.getTeamSize(me.board) >= 3 && opponents.length >= 2) {
    try {
      baseline = samples(side)
    } catch {
      // Some special effects need the full room. Leave those comparisons unscored.
    }
  }
  const average = (values: number[]) => Math.round(10 * values.reduce((a, b) => a + b, 0) / values.length) / 10
  const fielded = side.units.filter(unit => unit.y > 0)
  function compare(lineup: Side) {
    if (!baseline) return undefined
    try {
      const outcome = samples(lineup)
      const delta = outcome.map((value, index) => value - baseline![index])
      return { averageSwingGain: average(delta), wins: outcome.filter(value => value > 0).length,
        improved: delta.filter(value => value > 0).length, worse: delta.filter(value => value < 0).length, trials: outcome.length }
    } catch {
      return undefined
    }
  }
  function deploy(unit: Unit, y: number, level = side.level) {
    const x = [3, 4, 2, 5, 1, 6, 0, 7].find(x => !fielded.some(other => other.x === x && other.y === y))
    if (x === undefined) return undefined
    return { x, y, board: { ...side, level, units: side.units.map(other =>
      other.id === unit.id ? { ...other, x, y } : other) } }
  }
  return { side, scenario, deploy, compare, knownBoards, baseline: baseline && {
    averageSwing: average(baseline), wins: baseline.filter(value => value > 0).length, trials: baseline.length
  } }
}
