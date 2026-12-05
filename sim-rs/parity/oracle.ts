// Reference tracer: runs fights through the pinned upstream simulation and records
// every unit's state after each tick, so the Rust engine can be diffed field by field.
//
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts <cases.jsonl> <traces.jsonl>
//
// Each input line is a FightCase. Each output line is a Trace for the same case.
import { createReadStream, createWriteStream } from "node:fs"
import { createInterface } from "node:readline"
import { webcrypto } from "node:crypto"
import Simulation from "../../.upstream/app/core/simulation"
import { GameMode, Team } from "../../.upstream/app/types/enum/Game"
import { Passive } from "../../.upstream/app/types/enum/Passive"
import { FIGHTING_PHASE_DURATION } from "../../.upstream/app/config"
import { getWeather } from "../../.upstream/app/utils/weather"
import { AbilityStrategies } from "../../.upstream/app/core/abilities/abilities"
import { PursuitStrategy } from "../../.upstream/app/core/abilities/pursuit"
import PokemonFactory from "../../.upstream/app/models/pokemon-factory"
import { Pkm } from "../../.upstream/app/types/enum/Pokemon"
import { makePlayer as harnessPlayer, seededRandom, TICK_MS } from "../../engine"

// engine.ts makePlayer ends with player.updateSynergies(), whose updateWeatherRocks / updateTms /
// updateFishingRods rebuild the inventory from hidden per-player lists (weatherRocks, tms, ...)
// that a Side snapshot does not carry, so weather rocks vanish and TMs appear. A Side's items are
// the player's actual inventory at fight time (captureSide), so restore them exactly.
export type PlayerState = {
  life?: number; money?: number; streak?: number; maxInterest?: number; map?: string
  groundHoles?: number[]; berryTreesStages?: number[]; buriedItems?: (string | null)[]
  weatherRocks?: string[]; tms?: string[]; scarvesItems?: string[]
  regionalPokemons?: string[]; pokemonsPlayed?: string[]; titles?: string[]
  flowerPots?: { name: string; stars: number; hp: number; maxHP: number; atk: number; def: number; speDef: number; ap: number; items: string[] }[]
  isBot?: boolean; shopFreeRolls?: number
  team?: number // Team enum; the live room sets it before each fight (ghost opponents keep theirs)
  atlasUnlockedNodes?: string[] // v7 player.atlasManager.unlockedNodes (fights read ampharos, azurill, bidoof, loudred, ludicolo, looplet_*_buff)
}

function applyPlayerState(player: any, state: PlayerState) {
  for (const key of ["life", "money", "streak", "maxInterest", "map", "isBot", "shopFreeRolls", "team"] as const) {
    if (state[key] !== undefined) player[key] = state[key]
  }
  const replace = (target: any[], values?: unknown[]) => { if (values) { target.splice(0, target.length); target.push(...values) } }
  replace(player.groundHoles, state.groundHoles)
  replace(player.berryTreesStages, state.berryTreesStages)
  replace(player.buriedItems, state.buriedItems)
  replace(player.weatherRocks, state.weatherRocks)
  replace(player.tms, state.tms)
  replace(player.scarvesItems, state.scarvesItems)
  replace(player.regionalPokemons, state.regionalPokemons)
  if (state.pokemonsPlayed) { player.pokemonsPlayed.clear(); state.pokemonsPlayed.forEach((p: string) => player.pokemonsPlayed.add(p)) }
  if (state.titles) { player.titles.clear(); state.titles.forEach((t: string) => player.titles.add(t)) }
  if (state.atlasUnlockedNodes) { player.atlasManager.unlockedNodes.clear(); state.atlasUnlockedNodes.forEach((n: string) => player.atlasManager.unlockedNodes.add(n)) }
  if (state.flowerPots) {
    // Pot contents depend on the player's shuffled spawn order, so rebuild them from the capture.
    player.flowerPots = state.flowerPots.map(f => {
      const pot = PokemonFactory.createPokemonFromName(f.name as Pkm)
      Object.assign(pot, { stars: f.stars, hp: f.hp, maxHP: f.maxHP, atk: f.atk, def: f.def, speDef: f.speDef, ap: f.ap })
      f.items.forEach((it: string) => pot.items.add(it as any))
      return pot
    })
  }
}

function makePlayer(side: Side & { playerState?: PlayerState }, id: string, room: any) {
  const player = harnessPlayer(side, id, room)
  if (side.playerState) applyPlayerState(player, side.playerState)
  player.items.splice(0, player.items.length)
  player.items.push(...(side.items as any[]))
  return player
}
import type { Side } from "../../types"

export type FightCase = {
  id: string
  stage: number
  seed: number
  blue: Side
  red: Side
  pve?: boolean
  ghost?: boolean
  rule?: string | null
  tickMs?: number // live self-play uses 16; the lab harness uses 25
}

// One row per live unit per tick. Order matters: it is the simulation's iteration order.
export const FIELDS = ["uid", "team", "hp", "maxHP", "shield", "pp", "x", "y", "atk", "def", "speDef", "ap", "speed", "range", "critChance", "critPower", "luck", "status"] as const
export type Frame = { rng: number; units: (number | string)[][] }
export type Trace = {
  id: string
  weather: string
  winner: "blue" | "red" | "draw"
  ticks: number
  names: Record<string, string>
  frames: Frame[]
  casts: [number, string, string][]
  error?: string
}

const STATUS_BITS = ["burn", "silence", "fatigue", "freeze", "protect", "sleep", "confusion", "wound", "resurrection", "resurrecting", "paralysis", "pokerus", "possessed", "locked", "blinded", "armorReduction", "safeguard", "charm", "flinch", "electricField", "psychicField", "grassField", "fairyField", "spikeArmor", "magicBounce", "reflect", "light", "curse", "enraged", "skydiving", "tree", "flyawayDodge"] as const

function statusBits(status: Record<string, unknown>) {
  let bits = 0
  STATUS_BITS.forEach((name, i) => { if (status[name]) bits += 2 ** i })
  return bits
}

function roundTo(value: number) {
  return Math.round(value * 1e6) / 1e6
}

// Record every cast at the strategy level (the broadcast path only reaches spectators).
let castLog: ((id: string, skill: string) => void) | null = null
for (const [skill, strategy] of Object.entries(AbilityStrategies)) {
  const process = strategy.process
  strategy.process = function (this: unknown, pokemon: any, ...rest: unknown[]) {
    castLog?.(pokemon?.id ?? "", skill)
    return (process as any).call(this, pokemon, ...rest)
  } as typeof process
}
// PursuitEffect casts through a fresh `new PursuitStrategy()` (not the AbilityStrategies
// instance), so its follow-up casts are logged on the class prototype as well. The instance in
// AbilityStrategies keeps its own wrapper around the original function: no double logging.
{
  const proto = PursuitStrategy.prototype as any
  const process = proto.process
  proto.process = function (this: unknown, pokemon: any, ...rest: unknown[]) {
    castLog?.(pokemon?.id ?? "", "PURSUIT")
    return process.call(this, pokemon, ...rest)
  }
}

export function runCase(fc: FightCase, tickMs = fc.tickMs ?? TICK_MS, recordFrames = true, onSetup?: (sim: Simulation, setupRngCalls: number) => void): Trace {
  let elapsed = 0
  let rngCalls = 0
  let uuid = 0
  const timers: { at: number; run: () => void }[] = []
  const casts: Trace["casts"] = []
  const savedRandom = Math.random
  const savedNow = Date.now
  const savedTimeout = globalThis.setTimeout
  const savedUUID = webcrypto.randomUUID
  const schedule = (run: () => void, delay = 0) => timers.push({ at: elapsed + delay, run })
  let tick = 0
  const room: any = {
    state: {
      stageLevel: fc.stage, gameMode: GameMode.RANKED, specialGameRule: fc.rule ?? null,
      // Live GameRoom: time starts at FIGHTING_PHASE_DURATION and OnUpdateCommand subtracts dt
      // before simulations update. Upstream reads it (Zenith sun stone heal, heal broadcasts).
      time: FIGHTING_PHASE_DURATION,
      lightX: 3, lightY: 2, players: new Map(),
      shop: { magnetPull: () => null, pickFish: () => null }
    },
    clients: [],
    clock: { setTimeout: schedule },
    broadcast() {},
    computeRoundDamage: (team: Map<string, any>, stage: number) =>
      Math.ceil(stage / 2) + [...team.values()].filter(p => !p.isSpawn && p.passive !== Passive.INANIMATE).length,
    rankPlayers() {},
    spawnOnBench() {},
    checkEvolutionsAfterPokemonAcquired() {}
  }
  const random = seededRandom(fc.seed)
  Math.random = () => { rngCalls++; return random() }
  Date.now = () => 1_800_000_000_000 + elapsed
  globalThis.setTimeout = schedule as unknown as typeof setTimeout
  // Deterministic ids, so anything keyed or sorted by id matches the Rust engine.
  ;(webcrypto as any).randomUUID = () => "u" + String(++uuid).padStart(5, "0")
  ;(globalThis.crypto as any).randomUUID = (webcrypto as any).randomUUID
  castLog = (id, skill) => casts.push([tick, id, skill])
  const names: Record<string, string> = {}
  const frames: Frame[] = []
  try {
    const blue = makePlayer(fc.blue, "blue", room)
    const red = makePlayer(fc.red, fc.pve ? "pve" : "red", room)
    if (fc.ghost) red.simulationId = ""
    // initializeFightingPhase: blue (and PvE) players are BLUE; a non-ghost opponent is RED.
    if ((fc.blue as any).playerState?.team === undefined) blue.team = Team.BLUE_TEAM
    if (!fc.pve && !fc.ghost && (fc.red as any).playerState?.team === undefined) red.team = Team.RED_TEAM
    room.state.players.set(blue.id, blue)
    if (!fc.pve) room.state.players.set(red.id, red)
    const weather = getWeather(blue, fc.pve ? null : red, red.board, fc.ghost)
    const rngBeforeSetup = rngCalls
    // v7 initializeFightingPhase passes a PvE opponent as { id: "pve", board } instead of a Player.
    const sim = new Simulation("parity", room, blue, fc.pve ? { id: "pve", board: red.board } : red, fc.stage, weather, fc.ghost)
    if (onSetup) onSetup(sim, rngCalls - rngBeforeSetup)
    sim.start()
    const snapshot = () => {
      if (!recordFrames) return
      const units: Frame["units"] = []
      for (const team of [sim.blueTeam, sim.redTeam]) {
        team.forEach((p: any) => {
          names[p.id] = p.name
          units.push([p.id, p.team, roundTo(p.hp), roundTo(p.maxHP), roundTo(p.shield), roundTo(p.pp), p.positionX, p.positionY,
            roundTo(p.atk), roundTo(p.def), roundTo(p.speDef), roundTo(p.ap), roundTo(p.speed), p.range,
            roundTo(p.critChance), roundTo(p.critPower), roundTo(p.luck), statusBits(p.status)])
        })
      }
      frames.push({ rng: rngCalls, units })
    }
    snapshot()
    while (!sim.finished && elapsed < FIGHTING_PHASE_DURATION) {
      tick++
      elapsed += tickMs
      room.state.time -= tickMs
      if (timers.length) {
        for (const timer of timers.filter(timer => timer.at <= elapsed)) {
          timers.splice(timers.indexOf(timer), 1)
          timer.run()
        }
      }
      sim.update(tickMs)
      snapshot()
    }
    const winner = sim.winnerId === blue.id ? "blue" : sim.winnerId === red.id ? "red" : "draw"
    return { id: fc.id, weather, winner, ticks: tick, names, frames, casts }
  } catch (error) {
    return { id: fc.id, weather: "", winner: "draw", ticks: tick, names, frames, casts, error: String((error as Error)?.stack ?? error) }
  } finally {
    Math.random = savedRandom
    Date.now = savedNow
    globalThis.setTimeout = savedTimeout
    ;(webcrypto as any).randomUUID = savedUUID
    castLog = null
  }
}

async function main() {
  const [input, output] = process.argv.slice(2)
  if (!input || !output) throw new Error("usage: oracle.ts <cases.jsonl> <traces.jsonl>")
  const out = createWriteStream(output)
  let count = 0
  const started = performance.now()
  for await (const line of createInterface({ input: createReadStream(input) })) {
    if (!line.trim()) continue
    out.write(JSON.stringify(runCase(JSON.parse(line))) + "\n")
    count++
  }
  out.end()
  console.error(`traced ${count} fights in ${((performance.now() - started) / 1000).toFixed(1)}s`)
}

if (require.main === module) main()
