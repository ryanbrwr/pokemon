import Simulation from './.upstream/app/core/simulation'
import { AbilityStrategies } from './.upstream/app/core/abilities/abilities'
import { AbilityStrategy } from './.upstream/app/core/abilities/ability-strategy'
import Player from './.upstream/app/models/colyseus-models/player'
import PokemonFactory from './.upstream/app/models/pokemon-factory'
import { Pkm } from './.upstream/app/types/enum/Pokemon'
import { GameMode } from './.upstream/app/types/enum/Game'
import { Passive } from './.upstream/app/types/enum/Passive'
import { Ability } from './.upstream/app/types/enum/Ability'
import { Item, TMs, AbilityPerTM } from './.upstream/app/types/enum/Item'
import { Synergy } from './.upstream/app/types/enum/Synergy'
import { EffectEnum } from './.upstream/app/types/enum/Effect'
import { FAIRY_WANDS_BY_SYNERGY_LEVEL, FIGHTING_PHASE_DURATION } from './.upstream/app/config'
import { getWeather } from './.upstream/app/utils/weather'
import type { Bot, Scenario, Side, Unit } from './types'

// Entrainment can reach an inanimate unit, whose idle state casts without a target.
const entrainment = AbilityStrategies[Ability.ENTRAINMENT]
const processEntrainment = entrainment.process.bind(entrainment)
entrainment.process = (pokemon, board, target, crit, preventDefaultAnim) => {
  if (target) processEntrainment(pokemon, board, target, crit, preventDefaultAnim)
  else AbilityStrategy.prototype.process.call(entrainment, pokemon, board, target, crit, preventDefaultAnim)
}

export const TICK_MS = 25
export type Move = { unit: string; x: number; y: number }
export type FightResult = {
  outcome: 'win' | 'loss' | 'draw'
  weather: string
  seconds: number
  hpSwing: number
  remaining: [number, number]
  blue: { name: string; damage: number; diedAt: number | null }[]
  red: { name: string; damage: number; diedAt: number | null }[]
  casts: { t: number; ability: string }[]
}
type FightSummary = Pick<FightResult, 'outcome' | 'weather' | 'seconds' | 'hpSwing' | 'remaining'>
type FightOptions = { ghost?: boolean; life?: number; tickMs?: number }

export function seededRandom(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0
    let value = Math.imul(seed ^ seed >>> 15, 1 | seed)
    value ^= value + Math.imul(value ^ value >>> 7, 61 | value)
    return ((value ^ value >>> 14) >>> 0) / 4294967296
  }
}

export function describeUnit(unit: Unit) {
  if (unit.stars !== undefined) return unit
  const p = PokemonFactory.createPokemonFromName(unit.name as Pkm)
  return { ...unit, stars: p.stars, types: [...p.types] }
}

export function makeBotSide(bot: Bot, stage: number): Side | null {
  let step = 0
  let progress = 0
  for (let round = 1; round < stage; round++) {
    progress += 1
    const next = bot.steps[step + 1]
    if (next && progress >= next.roundsRequired) {
      step += 1
      progress -= next.roundsRequired
    }
  }
  const units = (bot.steps[step]?.board ?? [])
    .filter(p => p.y > 0 && p.name in Pkm)
    .map((p, i) => describeUnit({ id: 'bot-' + i, name: p.name, x: p.x, y: p.y, items: p.items ?? [] }))
  return units.length ? { name: bot.name, elo: bot.elo, units, items: [], level: units.length } : null
}

export function makePlayer(side: Side, id: string, room: any) {
  const player = new Player(id, side.name, side.elo ?? 0, 0, '0129/Normal', false, 1, new Map(), '', 'BASIC' as any, room.state)
  player.lightX = side.lightX ?? 3
  player.lightY = side.lightY ?? 2
  player.simulationId = 'practice'
  if (side.level) player.experienceManager.level = side.level
  player.items.push(...side.items as Item[])
  const wands = side.fairyWands?.length
    ? side.fairyWands
    : FAIRY_WANDS_BY_SYNERGY_LEVEL.map(tier => tier[Math.floor(Math.random() * tier.length)])
  player.fairyWands.push(...wands as Item[])
  player.bonusSynergies = new Map(side.bonuses ?? []) as Map<Synergy, number>

  for (const unit of side.units) {
    if (!(unit.name in Pkm) || unit.x < 0 || unit.x > 7 || unit.y < 0 || unit.y > 3) continue
    const p = PokemonFactory.createPokemonFromName(unit.name as Pkm)
    p.id = (id + '/' + unit.id) as typeof p.id
    p.positionX = unit.x
    p.positionY = unit.y
    if (unit.stats) Object.assign(p, unit.stats)
    if (unit.values) Object.assign(p, unit.values)
    if (unit.stars !== undefined) p.stars = unit.stars
    if (unit.skill) p.skill = unit.skill as typeof p.skill
    if (unit.passive) p.passive = unit.passive as Passive
    if (unit.types?.length) {
      p.types.clear()
      for (const type of unit.types) p.types.add(type as Synergy)
    }
    for (const item of unit.items as Item[]) {
      if ((TMs as readonly Item[]).includes(item)) {
        const ability = AbilityPerTM[item]
        if (ability && p.types.has(Synergy.HUMAN)) {
          p.tm = ability
          p.skill = ability
          p.maxPP = 100
        }
      } else {
        p.items.add(item)
      }
    }
    for (const dish of unit.dishes ?? []) p.dishes.add(dish as any)
    player.board.set(p.id, p)
  }
  player.updateSynergies()
  return player
}

export function applyMove(side: Side, move: Move, allowEmptyTransfer = false): Side {
  if (!Number.isInteger(move.x) || move.x < 0 || move.x > 7 || !Number.isInteger(move.y) || move.y < 0 || move.y > 3) {
    throw new Error('Choose a square on the board or bench.')
  }
  const units = side.units.map(p => ({ ...p }))
  const source = units.find(p => p.id === move.unit)
  if (!source) throw new Error('Choose a unit from the current board or bench.')
  const target = units.find(p => p.x === move.x && p.y === move.y)
  if (!allowEmptyTransfer && !target && (source.y === 0) !== (move.y === 0)) throw new Error('Select an occupied square to swap a benched and active unit.')
  if (target) {
    target.x = source.x
    target.y = source.y
  }
  source.x = move.x
  source.y = move.y
  return { ...side, units }
}

export function legalMoves(side: Side, allowEmptyTransfer = false): Move[] {
  const occupied = new Set(side.units.map(p => p.x + ',' + p.y))
  return side.units.flatMap(p => Array.from({ length: 32 }, (_, index) => {
    const x = index % 8
    const y = Math.floor(index / 8)
    return { unit: p.id, x, y }
  }).filter(m => (p.x !== m.x || p.y !== m.y) && (allowEmptyTransfer || (p.y === 0) === (m.y === 0) || occupied.has(m.x + ',' + m.y))))
}

function roundDamage(team: Map<string, any>, stage: number) {
  return Math.ceil(stage / 2) + [...team.values()].filter(p => !p.isSpawn && p.passive !== Passive.INANIMATE).length
}

export function fight(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed = false, opponentKind: "player" | "pve" = "player", options?: FightOptions): FightResult {
  return simulateFight(scenario, player, opponent, seed, playerWasRed, opponentKind, options, true)
}

export function fightSummary(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed = false, opponentKind: "player" | "pve" = "player", options?: FightOptions): FightSummary {
  return simulateFight(scenario, player, opponent, seed, playerWasRed, opponentKind, options, false)
}

function simulateFight(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed: boolean, opponentKind: "player" | "pve", options: FightOptions | undefined, captureDetails: true): FightResult
function simulateFight(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed: boolean, opponentKind: "player" | "pve", options: FightOptions | undefined, captureDetails: false): FightSummary
function simulateFight(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed: boolean, opponentKind: "player" | "pve", options: FightOptions | undefined, captureDetails: boolean): FightSummary | FightResult {
  let elapsed = 0
  const timers: { at: number; run: () => void }[] = []
  const casts: FightResult['casts'] | undefined = captureDetails ? [] : undefined
  const savedRandom = Math.random
  const savedNow = Date.now
  const savedTimeout = globalThis.setTimeout
  const schedule = (run: () => void, delay = 0) => timers.push({ at: elapsed + delay, run })
  const room: any = {
    state: {
      stageLevel: scenario.stage, gameMode: GameMode.RANKED, specialGameRule: scenario.rule,
      lightX: 3, lightY: 2, players: new Map(),
      shop: { magnetPull: () => null, pickFish: () => null }
    },
    clients: [],
    clock: { setTimeout: schedule },
    broadcast(type: string, data: { skill?: string }) {
      if (casts && type === 'ABILITY' && data?.skill) casts.push({ t: elapsed / 1000, ability: data.skill })
    },
    computeRoundDamage: roundDamage,
    rankPlayers() {},
    spawnOnBench() {},
    checkEvolutionsAfterPokemonAcquired() {}
  }
  Math.random = seededRandom(seed)
  Date.now = () => 1_800_000_000_000 + elapsed
  globalThis.setTimeout = schedule as unknown as typeof setTimeout
  try {
    const mine = makePlayer(player, 'player', room)
    const theirs = makePlayer(opponent, opponentKind === 'pve' ? 'pve' : 'opponent', room)
    if (options?.life !== undefined) mine.life = options.life
    if (options?.ghost) theirs.simulationId = ''
    room.state.players.set(mine.id, mine)
    if (opponentKind === 'player') room.state.players.set(theirs.id, theirs)
    const mineIsRed = opponentKind === 'player' && playerWasRed
    const left = mineIsRed ? theirs : mine
    const right = mineIsRed ? mine : theirs
    const weather = getWeather(left, opponentKind === "pve" ? null : right, right.board, options?.ghost)
    const sim = new Simulation('practice', room, left, right, scenario.stage, weather, options?.ghost)
    sim.start()
    const mineTeam = mineIsRed ? sim.redTeam : sim.blueTeam
    const theirTeam = mineIsRed ? sim.blueTeam : sim.redTeam
    const mineMeter = mineIsRed ? sim.redDpsMeter : sim.blueDpsMeter
    const theirMeter = mineIsRed ? sim.blueDpsMeter : sim.redDpsMeter
    const capture = (team: typeof sim.blueTeam) => new Map(Array.from(team.entries()).map(([id, p]) => [id, { name: p.name, diedAt: null as number | null }]))
    const mineTracked = captureDetails ? capture(mineTeam) : undefined
    const theirTracked = captureDetails ? capture(theirTeam) : undefined
    function track(team: typeof sim.blueTeam, tracking: ReturnType<typeof capture>) {
      for (const [id, info] of tracking) {
        if (!team.has(id) && info.diedAt === null) info.diedAt = elapsed / 1000
      }
    }

    const tickMs = options?.tickMs ?? TICK_MS
    while (!sim.finished && elapsed < FIGHTING_PHASE_DURATION) {
      elapsed += tickMs
      if (timers.length) {
        for (const timer of timers.filter(timer => timer.at <= elapsed)) {
          timers.splice(timers.indexOf(timer), 1)
          timer.run()
        }
      }
      sim.update(tickMs)
      if (mineTracked && theirTracked) {
        track(mineTeam, mineTracked)
        track(theirTeam, theirTracked)
      }
    }

    const outcome = sim.winnerId === mine.id ? 'win' : sim.winnerId === theirs.id ? 'loss' : 'draw'
    function report(tracking: ReturnType<typeof capture>, meter: typeof sim.blueDpsMeter) {
      return [...tracking].map(([id, info]) => {
        const data = meter.get(id)
        return { ...info, damage: (data?.physicalDamage ?? 0) + (data?.specialDamage ?? 0) + (data?.trueDamage ?? 0) }
      }).sort((a, b) => b.damage - a.damage)
    }
    const summary: FightSummary = {
      outcome, weather, seconds: elapsed / 1000,
      hpSwing: outcome === 'win' ? roundDamage(mineTeam as any, scenario.stage)
        : -roundDamage(outcome === 'loss' ? theirTeam as any : new Map(), scenario.stage),
      remaining: [mineTeam.size, theirTeam.size],
    }
    return casts && mineTracked && theirTracked
      ? { ...summary, blue: report(mineTracked, mineMeter), red: report(theirTracked, theirMeter), casts }
      : summary
  } finally {
    Math.random = savedRandom
    Date.now = savedNow
    globalThis.setTimeout = savedTimeout
  }
}
