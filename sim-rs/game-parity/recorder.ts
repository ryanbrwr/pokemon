// Records real headless self-play games (full-match/self-play.ts) as decision logs that
// game-oracle.ts replays without any lab policy code. Bundled with self-play so it patches the same
// upstream classes, in the parent and in every forked worker.
//
// Build + run (from the lab root):
//   .full-upstream/node_modules/.bin/esbuild sim-rs/game-parity/recorder.ts --bundle --platform=node \
//     --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=sim-rs/game-parity/.build/recorder.cjs
//   PAC_GAME_LOG_DIR=sim-rs/game-parity/data/logs NODE_PATH=$PWD/.full-upstream/node_modules \
//     node sim-rs/game-parity/.build/recorder.cjs --candidate=full-match/benchmark/craft-v6.json \
//     --opponent=full-match/benchmark/craft-v5.json --seed=1900000001 --validation-games=8 --workers=4 --output=<scratch>
//
// Boundary: every top-level entry into the engine made on the live room, in order:
//   dispatcher.dispatch(command, payload)  (player commands and OnUpdateCommand ticks)
//   GameRoom.prototype.pickChoice(...)     (the lab picks prompts by calling the room method)
//   TrainingRoom.unlockAtlasNode(id, node)  (v7 Atlas; the Transfer.ATLAS_NODE message handler)
//   room.miniGame.applyVector(id, x, y)    (carousel steering)
//   room.clock.tick()                      (the simulated clock; fires room timers)
//   writes of state.time made outside the engine (TrainingRoom.tick's advance, preparation timers)
// plus the positions of the lobby Math.random stream and of the uuid counter whenever lab code
// moved them between two entries. See README.md.
import { gzipSync } from "node:zlib"
import { mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { performance } from "node:perf_hooks"
import { createHash } from "node:crypto"
import { Dispatcher } from "@colyseus/command"
import GameRoom from "../../.full-upstream/app/rooms/game-room"
import { MiniGame } from "../../.full-upstream/app/core/mini-game"
import Simulation from "../../.full-upstream/app/core/simulation"
import { OnUpdateCommand } from "../../.full-upstream/app/rooms/commands/game-commands"
import { activeRooms, TrainingRoom } from "../../full-match/room"
import {
  installHarness, rng, uuid, clock, commandName, encodePayload, compress, snapshot, hashOf, placements,
  LOG_FORMAT, UPSTREAM_REV, type Event,
} from "./common"

installHarness()
const dir = process.env.PAC_GAME_LOG_DIR
const hashMode = process.env.PAC_GAME_HASH ?? "all" // "all": after every command and transition; "phase": transitions only

type Game = {
  room: any; ready: boolean; match: any; events: Event[]
  expRng: number; expUuid: number; lastTime: number
  started: number; eventTime: number
  stats: Record<string, number>; commands: Record<string, number>
  header: Record<string, unknown>; nested: { args: unknown[]; supers: unknown[][] }[]
}
const META = new Set(["S", "T", "R", "X", "H"])
let game: Game | undefined
let pendingMatch: any
let depth = 0
let nestedStack: { args: unknown[]; supers: unknown[][] }[] = []

if (dir) {
  mkdirSync(dir, { recursive: true })
  // Registered before self-play's own listener, so it runs first, before play() starts.
  process.on("message", (message: any) => {
    if (message?.type !== "self-play-match") return
    pendingMatch = message.match
    uuid.n = 0
    clock.room = undefined
    clock.fightStart = 0
  })

  const register = activeRooms.set.bind(activeRooms)
  activeRooms.set = (id: string, room: any) => {
    if (room.headless && pendingMatch) attach(room, pendingMatch)
    return register(id, room)
  }

  const dispatch = Dispatcher.prototype.dispatch
  ;(Dispatcher.prototype as any).dispatch = function (this: any, command: any, payload: any) {
    if (!game?.ready || depth > 0 || this.room !== game.room) return dispatch.call(this, command, payload)
    const ev: Event = command instanceof OnUpdateCommand && payload && Object.keys(payload).length === 1
      ? ["U", payload.deltaTime] : ["D", safeName(command), encodePayload(payload) as any]
    return runEvent(ev, () => dispatch.call(this, command, payload))
  }

  const grant = TrainingRoom.prototype.applyPolicyGrant
  TrainingRoom.prototype.applyPolicyGrant = function (player, changes) {
    if (!game?.ready || depth > 0 || this !== game.room) return grant.call(this, player, changes)
    return runEvent(["G", player.id, changes], () => grant.call(this, player, changes))
  }

  const pick = GameRoom.prototype.pickChoice
  GameRoom.prototype.pickChoice = function (this: any, ...args: any[]) {
    if (!game?.ready || this !== game.room) return pick.apply(this, args as any)
    if (depth > 0) {
      nestedStack[nestedStack.length - 1]?.supers.push(normalizePick(args))
      return pick.apply(this, args as any)
    }
    return runEvent(["P", ...normalizePick(args)], () => pick.apply(this, args as any))
  }

  const atlas = TrainingRoom.prototype.unlockAtlasNode
  TrainingRoom.prototype.unlockAtlasNode = function (this: any, playerId: string, nodeId: any) {
    if (!game?.ready || depth > 0 || this !== game.room) return atlas.call(this, playerId, nodeId)
    return runEvent(["A", playerId, nodeId], () => atlas.call(this, playerId, nodeId))
  }

  const vector = MiniGame.prototype.applyVector
  MiniGame.prototype.applyVector = function (this: any, id: string, x: number, y: number) {
    if (!game?.ready || depth > 0 || this !== game.room.miniGame) return vector.call(this, id, x, y)
    return runEvent(["V", id, x, y], () => vector.call(this, id, x, y))
  }

  const start = Simulation.prototype.start
  Simulation.prototype.start = function (this: any, ...args: unknown[]) {
    if (clock.room && this.room === clock.room) clock.fightStart = clock.room.clock.currentTime
    return (start as any).apply(this, args)
  }

  const dispose = TrainingRoom.prototype.onDispose
  TrainingRoom.prototype.onDispose = async function (this: any) {
    if (game && game.room === this) finish("disposed before the game finished")
    return dispose.call(this)
  }
}

function safeName(command: any) {
  try { return commandName(command) } catch {
    if (game) game.stats.unknownCommands = (game.stats.unknownCommands ?? 0) + 1
    return "?" + command.constructor?.name
  }
}

function normalizePick(args: any[]) {
  return [args[0], args[1], args[2], args[3] === true]
}

function attach(room: any, match: any) {
  pendingMatch = undefined
  const seats = match.seats.map((s: any) => ({
    entrant: s.id, policy: createHash("sha1").update(JSON.stringify(s.policy ?? null)).digest("hex").slice(0, 12),
    learner: !!s.learner,
  }))
  game = {
    room, ready: false, match, events: [], expRng: 0, expUuid: 0, lastTime: 0, started: performance.now(), eventTime: 0,
    stats: { policyDraws: 0, policyUuids: 0, skips: 0, literalDraws: 0, timeWrites: 0, nestedPickDeviations: 0, mixedStreamEvents: 0, hashes: 0 },
    commands: {}, nested: [],
    header: { format: LOG_FORMAT, upstream: UPSTREAM_REV, seed: match.seed, seats, hashMode,
      run: process.env.PAC_GAME_RUN ? JSON.parse(process.env.PAC_GAME_RUN) : null,
      env: { PAC_NO_SCHEMA_TRACKING: process.env.PAC_NO_SCHEMA_TRACKING ?? null },
      match: Object.fromEntries(Object.entries(match).filter(([k, v]) => k !== "seats" && typeof v !== "object")) },
  }
  const clear = room.setSimulationInterval.bind(room)
  room.setSimulationInterval = (...args: unknown[]) => {
    const result = clear(...args)
    if (!args.length && game && game.room === room && !game.ready) ready(room)
    return result
  }
}

function ready(room: any) {
  const g = game!
  rng.match = rng.current
  clock.room = room
  clock.fightStart = room.clock.currentTime
  const init = snapshot(room)
  const deerling = room.additionalRarePool.find((pkm: string) => /^DEERLING_(SPRING|SUMMER|AUTUMN|WINTER)$/.test(pkm))
  if (deerling) g.header.seasonalDeerling = deerling
  g.header.ready = { rng: rng.match.n, uuid: uuid.n, time: room.state.time, hash: hashOf(init), state: init }
  g.expRng = rng.match.n
  g.expUuid = uuid.n
  g.lastTime = room.state.time
  g.ready = true
  // Seat ids in room order: play() maps state.players order to match.seats order.
  ;(g.header.seats as any[]).forEach((s, i) => { s.id = [...room.state.players.keys()][i] })
  const tick = room.clock.tick
  room.clock.tick = function (this: any) {
    if (!game?.ready || depth > 0 || game.room !== room) return tick.call(this)
    return runEvent(["K", this.now() - this.currentTime], () => tick.call(this))
  }
  // Nested room.pickChoice calls (upstream auto-picks) go through the lab override first.
  const override = room.pickChoice
  room.pickChoice = function (this: any, ...args: any[]) {
    if (depth === 0 || !game?.ready) return override.apply(this, args)
    const group = { args: normalizePick(args), supers: [] as unknown[][] }
    nestedStack.push(group)
    try { return override.apply(this, args) } finally { nestedStack.pop(); game.nested.push(group) }
  }
}

function runEvent<T>(ev: Event, run: () => T): T {
  const g = game!
  const state = g.room.state
  if (state.time !== g.lastTime) { g.events.push(["T", state.time]); g.stats.timeWrites++ }
  const m = rng.match!
  if (m.n !== g.expRng || uuid.n !== g.expUuid) {
    g.stats.skips++
    g.stats.policyDraws += m.n - g.expRng
    g.stats.policyUuids += uuid.n - g.expUuid
    g.events.push(["S", m.n, uuid.n])
  }
  const before = [state.phase, state.stageLevel, state.gameFinished]
  const literal = rng.current !== m
  rng.capture = []
  const startN = m.n
  g.nested = []
  const index = g.events.length
  g.events.push(ev)
  const t0 = performance.now()
  depth++
  try {
    return run()
  } finally {
    depth--
    g.eventTime += performance.now() - t0
    const captured = rng.capture
    rng.capture = null
    if (captured.length && (!literal || m.n !== startN)) g.stats.mixedStreamEvents++
    if (captured.length) { g.events.splice(index, 0, ["R", captured]); g.stats.literalDraws += captured.length }
    const deviations = g.nested.flatMap((group, ordinal) =>
      group.supers.length === 1 && JSON.stringify(group.supers[0]) === JSON.stringify(group.args) ? [] : [[ordinal, group.supers]])
    if (deviations.length) { g.events.splice(index, 0, ["X", deviations]); g.stats.nestedPickDeviations += deviations.length }
    g.expRng = m.n
    g.expUuid = uuid.n
    g.lastTime = state.time
    const kind = ev[0] === "D" ? ev[1] as string : ev[0] as string
    g.commands[kind] = (g.commands[kind] ?? 0) + 1
    const transition = before[0] !== state.phase || before[1] !== state.stageLevel || before[2] !== state.gameFinished
    const command = ev[0] === "D" || ev[0] === "P" || ev[0] === "V" || ev[0] === "G" || ev[0] === "A"
    if (transition || command && hashMode === "all") {
      g.events.push(["H", hashOf(snapshot(g.room)), m.n, uuid.n])
      g.stats.hashes++
    }
    if (state.gameFinished) finish()
  }
}

function finish(incomplete?: string) {
  const g = game
  if (!g || !g.ready) return
  game = undefined
  const room = g.room
  const final = snapshot(room)
  const wall = performance.now() - g.started
  const raw = g.events.filter(e => !META.has(e[0] as string)).length
  const events = compress(g.events)
  const seats = (g.header.seats as any[]).map(s => s.entrant[0]).join("")
  const name = `${g.header.seed}-${seats}${incomplete ? "-incomplete" : ""}`
  const footer = {
    end: true, incomplete: incomplete ?? null, events: raw, stage: room.state.stageLevel, phase: room.state.phase,
    rng: rng.match!.n, uuid: uuid.n, placements: placements(room), hash: hashOf(final), state: final,
    stats: { ...g.stats, wallMs: Math.round(wall), engineMs: Math.round(g.eventTime), policyMs: Math.round(wall - g.eventTime) },
    commands: g.commands,
  }
  const lines = [JSON.stringify(g.header), ...events.map(e => JSON.stringify(e)), JSON.stringify(footer)]
  writeFileSync(join(dir!, name + ".log.jsonl.gz"), gzipSync(lines.join("\n") + "\n", { level: 6 }))
}

// eslint-disable-next-line @typescript-eslint/no-require-imports
require("../../full-match/self-play")
