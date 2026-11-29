import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { OnBuyPokemonCommand } from "../.full-upstream/app/rooms/commands/game-commands"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { getFreeSpaceOnBench, getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { fightSummary } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"

/**
 * Tempo test: choose early purchases and the fielded team by exact combat simulation
 * against the boards the lobby showed last round, instead of Craft's rules of thumb.
 */
export type GreedyScouts = Map<string, Side>
const columns = [3, 4, 2, 5, 1, 6, 0, 7]
const threshold = 0.5

export function scoutLobby(room: TrainingRoom): GreedyScouts {
  return new Map([...room.state.players.values()].filter(player => player.alive &&
    [...player.board.values()].some(unit => unit.positionY > 0)).map(player => [player.id, captureSide(player)]))
}

function evaluator(room: TrainingRoom, player: Player, scouts: GreedyScouts) {
  const rivals = [...room.state.players.values()].filter(other => other.alive && other.id !== player.id && scouts.has(other.id))
    .sort((a, b) => b.life - a.life).slice(0, 3).map(other => scouts.get(other.id)!)
  if (!rivals.length) return
  const base = captureSide(player)
  const scenario: Scenario = {
    id: "early-greedy", label: "", stage: room.state.stageLevel, hp: player.life, gold: player.money, shop: [], xp: 0, freeRolls: 0,
    additions: [], player: base, opponent: rivals[0], original: "", weather: "", rule: room.state.specialGameRule || null, playerWasRed: false
  }
  // The same seeds score every candidate board, so differences come from the board alone.
  const score = (side: Side) => {
    let total = 0
    for (const [index, rival] of rivals.entries()) {
      try { total += fightSummary(scenario, side, rival, room.state.stageLevel * 977 + index, index % 2 === 1).hpSwing }
      catch { return -Infinity }
    }
    return total / rivals.length
  }
  return { base, score }
}

function freeSquare(units: Unit[], melee: boolean) {
  for (const y of melee ? [3, 2, 1] : [1, 2, 3]) for (const x of columns) {
    if (!units.some(unit => unit.x === x && unit.y === y)) return { x, y }
  }
}

/** Buy the shop unit that most improves the simulated next fight, before Craft spends the rest. */
export function greedyPurchases(room: TrainingRoom, player: Player, scouts: GreedyScouts) {
  const rule = room.state.specialGameRule
  let made = 0
  for (let purchase = 0; purchase < 3; purchase++) {
    const judge = evaluator(room, player, scouts)
    if (!judge || getFreeSpaceOnBench(player.board) < 1) return made
    const fielded = judge.base.units.filter(unit => unit.y > 0)
    const capacity = getMaxTeamSize(player.experienceManager.level, rule)
    const current = judge.score(judge.base)
    let best: { index: number; gain: number } | undefined
    for (const [index, name] of [...player.shop].entries()) {
      if (name === Pkm.DEFAULT || getBuyPrice(name, rule) > player.money) continue
      const melee = getPokemonData(name).range <= 1
      const recruit = (x: number, y: number): Unit => ({ id: "recruit", name, x, y, items: [] })
      const boards: Side[] = []
      if (room.getTeamSize(player.board) < capacity) {
        const square = freeSquare(judge.base.units, melee)
        if (square) boards.push({ ...judge.base, units: [...judge.base.units, recruit(square.x, square.y)] })
      } else for (const outgoing of fielded) {
        boards.push({ ...judge.base, units: judge.base.units.map(unit => unit === outgoing ? recruit(unit.x, unit.y) : unit) })
      }
      for (const board of boards) {
        const gain = judge.score(board) - current
        if (gain >= threshold && (!best || gain > best.gain)) best = { index, gain }
      }
    }
    if (!best) return made
    const before = player.money
    room.dispatcher.dispatch(new OnBuyPokemonCommand(), { playerId: player.id, index: best.index })
    if (player.money >= before) return made
    made++
  }
  return made
}

/** After Craft has prepared, field the owned units that simulate best. */
export function greedyLineup(room: TrainingRoom, player: Player, scouts: GreedyScouts) {
  const client = room.fakeClient(player.id)
  let made = 0
  for (let pass = 0; pass < 3; pass++) {
    const judge = evaluator(room, player, scouts)
    if (!judge) return made
    const movable = (unit: Unit) => {
      const pokemon = player.board.get(unit.id)
      return !!pokemon && pokemon.canBePlaced && pokemon.canBeBenched && pokemon.doesCountForTeamSize
    }
    const bench = judge.base.units.filter(unit => unit.y === 0 && movable(unit))
    const fielded = judge.base.units.filter(unit => unit.y > 0 && movable(unit))
    const capacity = getMaxTeamSize(player.experienceManager.level, room.state.specialGameRule)
    const current = judge.score(judge.base)
    let best: { id: string; x: number; y: number; gain: number } | undefined
    for (const incoming of bench) {
      const targets: { x: number; y: number; outgoing?: Unit }[] = []
      if (room.getTeamSize(player.board) < capacity) {
        const square = freeSquare(judge.base.units, (incoming.stats?.range ?? 1) <= 1)
        if (square) targets.push(square)
      } else for (const outgoing of fielded) targets.push({ x: outgoing.x, y: outgoing.y, outgoing })
      for (const target of targets) {
        const units = judge.base.units.map(unit => unit === incoming ? { ...unit, x: target.x, y: target.y }
          : unit === target.outgoing ? { ...unit, x: incoming.x, y: incoming.y } : unit)
        const gain = judge.score({ ...judge.base, units }) - current
        if (gain >= threshold && (!best || gain > best.gain)) best = { id: incoming.id, x: target.x, y: target.y, gain }
      }
    }
    if (!best) return made
    room.move(client, best.id, best.x, best.y)
    made++
  }
  return made
}
