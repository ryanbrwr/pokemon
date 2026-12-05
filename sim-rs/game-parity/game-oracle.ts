// Reference replayer: rebuilds the headless self-play room with the recorded seed and replays a
// decision log (recorder.ts) through the pinned upstream engine, with no lab policy code, emitting
// a game trace: a canonical state snapshot (as a diff) after every command and phase transition.
//
// Build + run (from the lab root):
//   node sim-rs/tools/bundle.mjs sim-rs/game-parity/game-oracle.ts sim-rs/game-parity/.build/game-oracle.cjs
//   NODE_PATH=$PWD/.full-upstream/node_modules node sim-rs/game-parity/.build/game-oracle.cjs \
//     <log.jsonl.gz | dir>... [--out=<trace dir>] [--no-trace] [--no-check] [--reverse] [--repeat=N] [--quiet]
//
// Exit code 1 if any game diverges from its log (hash checkpoints, counters, final state).
import { mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs"
import { basename, join } from "node:path"
import { gunzipSync, gzipSync } from "node:zlib"
import { performance } from "node:perf_hooks"
import { Server, matchMaker } from "colyseus"
import { WebSocketTransport } from "@colyseus/ws-transport"
import GameRoom from "../../.full-upstream/app/rooms/game-room"
import Simulation from "../../.full-upstream/app/core/simulation"
import { OnUpdateCommand } from "../../.full-upstream/app/rooms/commands/game-commands"
import type { AtlasNodeId } from "../../.full-upstream/app/config/game/atlas"
import { activeRooms, TrainingRoom } from "../../full-match/room"
import {
  installHarness, rng, uuid, clock, seeded, commandClasses, decodePayload, expand, snapshot, hashOf, placements, diff,
  applySchemaTracking, LOG_FORMAT, TRACE_FORMAT, type Event,
} from "./common"

installHarness()
applySchemaTracking(process.env.PAC_NO_SCHEMA_TRACKING)
// PAC_TRACE_EVENTS=from:to: also write a step after every event in that range (debugging)
const [traceFrom, traceTo] = (process.env.PAC_TRACE_EVENTS ?? "-1:-1").split(":").map(Number)
const traceWindow = (ev: number) => ev >= traceFrom && ev <= traceTo

// Per-event replay context for nested room.pickChoice calls (see recorder "X" events).
let nestedPlan: Map<number, unknown[][]> | undefined
let nestedOrdinal = 0
let inEvent = false

class ReplayRoom extends TrainingRoom {
  pickChoice(playerId: string, choiceId: string, choiceIndex: number) {
    if (inEvent) {
      const supers = nestedPlan?.get(nestedOrdinal++)
      if (supers) {
        for (const args of supers) GameRoom.prototype.pickChoice.apply(this, args as any)
        return
      }
    }
    return GameRoom.prototype.pickChoice.call(this, playerId, choiceId, choiceIndex)
  }
}

// Combat time: Simulation.start/update of the lobby's fights (fight setup in initializeFightingPhase is
// counted as non-combat).
let combatMs = 0
const start = Simulation.prototype.start
Simulation.prototype.start = function pacCombatStart(this: any, ...args: unknown[]) {
  if (clock.room && this.room === clock.room) clock.fightStart = clock.room.clock.currentTime
  const t0 = performance.now()
  try { return (start as any).apply(this, args) } finally { combatMs += performance.now() - t0 }
}
const update = Simulation.prototype.update
Simulation.prototype.update = function pacCombatUpdate(this: any, ...args: unknown[]) {
  const t0 = performance.now()
  try { return (update as any).apply(this, args) } finally { combatMs += performance.now() - t0 }
}

const runners = new Map<string, (f: () => void) => void>()
function runner(kind: string) {
  let r = runners.get(kind)
  if (!r) {
    // A real function name (not a computed key) so V8's profiler reports it.
    r = new Function(`return function ev_${kind.replace(/\W/g, "_")}(f) { return f() }`)() as (f: () => void) => void
    runners.set(kind, r)
  }
  return r
}

type Timing = { events: number; steps: number; engineMs: number; combatMs: number; snapshotMs: number; wallMs: number }
export type GameResult = { name: string; ok: boolean; errors: string[]; steps: number; timing: Timing; placements: unknown }

// The whole log is read before the room exists and the replay never awaits between events. The live
// self-play loop only ever yields microtasks mid-game; a macrotask turn would let background timers
// (colyseus stats/transport, pm2 metrics, the patch interval) run and draw from the lobby Math.random
// stream, which is exactly what an async (readline) reader did.
function* lines(file: string) {
  const raw = readFileSync(file)
  const text = (file.endsWith(".gz") ? gunzipSync(raw) : raw).toString("utf8")
  for (const line of text.split("\n")) if (line) yield line
}

let server: Server | undefined
async function ensureServer() {
  if (server) return
  server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("game-replay", ReplayRoom)
  await server.listen(0, "127.0.0.1")
}

export async function replay(file: string, traceOut?: string, quiet = false, check = true): Promise<GameResult> {
  await ensureServer()
  const name = basename(file).replace(/\.log\.jsonl(\.gz)?$/, "")
  const errors: string[] = []
  const fail = (message: string) => { if (errors.length < 20) errors.push(message) }
  const it = lines(file)[Symbol.iterator]()
  const header = JSON.parse(it.next().value as string)
  if (header.format !== LOG_FORMAT) throw new Error(file + ": not a " + LOG_FORMAT + " log")
  if ((header.env?.PAC_NO_SCHEMA_TRACKING ?? null) !== (process.env.PAC_NO_SCHEMA_TRACKING ?? null)) {
    throw new Error(file + ": recorded with PAC_NO_SCHEMA_TRACKING=" + header.env.PAC_NO_SCHEMA_TRACKING + "; replay with the same setting")
  }
  const wall0 = performance.now()
  // Same order as full-match/self-play.ts play(): lobby stream, room key uuid, createRoom.
  uuid.n = 0
  clock.room = undefined
  clock.fightStart = 0
  Math.random = seeded(header.seed)
  rng.match = rng.current
  const key = crypto.randomUUID()
  const { roomId } = await matchMaker.createRoom("game-replay", { key, agents: false, headless: true })
  const room = activeRooms.get(roomId)! as any
  room.setSimulationInterval()
  let simTime = room.clock.currentTime
  Object.assign(room.clock, { now: () => simTime })
  clock.room = room
  clock.fightStart = room.clock.currentTime
  const savedTimeout = globalThis.setTimeout
  globalThis.setTimeout = ((callback: (...args: unknown[]) => void, delay?: number, ...args: unknown[]) =>
    room.clock.setTimeout(callback, delay ?? 0, ...args)) as unknown as typeof setTimeout

  const ready = header.ready
  let prev = snapshot(room)
  if (rng.match!.n !== ready.rng || uuid.n !== ready.uuid) fail(`room creation: rng ${rng.match!.n}/${ready.rng} uuid ${uuid.n}/${ready.uuid}`)
  if (hashOf(prev) !== ready.hash) fail("room creation: initial state hash differs from the recorded one")
  if (room.state.time !== ready.time) fail("room creation: state.time differs")

  const trace: string[] | undefined = traceOut ? [] : undefined
  const gz = trace && { write: (line: string) => { trace.push(line) } }
  if (gz) {
    gz.write(JSON.stringify({ format: TRACE_FORMAT, game: name, seed: header.seed, seats: header.seats }) + "\n")
    gz.write(JSON.stringify({ step: 0, ev: -1, kind: "init", stage: room.state.stageLevel, phase: room.state.phase, rng: rng.match!.n, uuid: uuid.n, state: prev }) + "\n")
  }
  const timing: Timing = { events: 0, steps: 0, engineMs: 0, combatMs: 0, snapshotMs: 0, wallMs: 0 }
  const combat0 = combatMs
  let literal: number[] | undefined
  let footer: any
  let evIndex = -1
  let step = 0
  let lastKind = ""
  let fresh: ReturnType<typeof snapshot> | undefined // snapshot taken after the latest event, if any
  const state = room.state

  const runEvent = (ev: Event) => {
    const match = rng.match!
    if (literal) {
      const values = literal
      let k = 0
      Math.random = () => {
        if (k >= values.length) throw new Error("literal draws exhausted at event " + evIndex)
        return values[k++]
      }
      literal = undefined
      try { execute(ev) } finally {
        Math.random = match.fn
        if (k !== values.length) fail(`event ${evIndex}: used ${k} of ${values.length} recorded literal draws`)
      }
    } else execute(ev)
  }
  const execute = (ev: Event) => {
    inEvent = true
    nestedOrdinal = 0
    try {
      // Named per event kind (ev_K, ev_OnBuyPokemonCommand, ...) so --cpu-prof profiles split by kind.
      runner(ev[0] === "D" ? ev[1] as string : ev[0] as string)(() => executeKind(ev))
    } finally {
      inEvent = false
      nestedPlan = undefined
    }
  }
  const executeKind = (ev: Event) => {
    {
      switch (ev[0]) {
        case "K": simTime += ev[1] as number; room.clock.tick(); break
        case "U": room.dispatcher.dispatch(new OnUpdateCommand(), { deltaTime: ev[1] }); break
        case "D": {
          const Command = commandClasses.get(ev[1] as string)
          if (!Command) throw new Error("unknown command " + ev[1])
          room.dispatcher.dispatch(new Command(), decodePayload(ev[2]))
          break
        }
        case "P": GameRoom.prototype.pickChoice.call(room, ev[1] as string, ev[2] as string, ev[3] as number); break
        case "A": room.unlockAtlasNode(ev[1] as string, ev[2] as AtlasNodeId); break
        case "G": room.applyPolicyGrant(state.players.get(ev[1]), ev[2]); break
        case "V": room.miniGame.applyVector(ev[1], ev[2], ev[3]); break
        default: throw new Error("unknown event " + JSON.stringify(ev))
      }
    }
  }

  function* events() {
    for (;;) {
      const next = it.next()
      if (next.done) return
      const value = JSON.parse(next.value as string)
      if (!Array.isArray(value)) { footer = value; return }
      yield value as Event
    }
  }
  // Expand "*" blocks lazily.
  function* expanded() {
    for (const e of events()) yield* expand([e])
  }

  try {
    for (const ev of expanded()) {
      switch (ev[0]) {
        case "S": {
          const [target, ids] = [ev[1] as number, ev[2] as number]
          const match = rng.match!
          if (match.n > target) fail(`event ${evIndex + 1}: lobby stream at ${match.n}, past the recorded ${target}`)
          while (match.n < target) match.wrapper()
          if (uuid.n > ids) fail(`event ${evIndex + 1}: uuid counter at ${uuid.n}, past the recorded ${ids}`)
          uuid.n = ids
          continue
        }
        case "T": state.time = ev[1]; continue
        case "R": literal = ev[1] as number[]; continue
        case "X": nestedPlan = new Map((ev[1] as [number, unknown[][]][]).map(([o, s]) => [o, s])); continue
        case "H": {
          if (rng.match!.n !== ev[2] || uuid.n !== ev[3]) fail(`event ${evIndex} (${lastKind}): counters rng ${rng.match!.n}/${ev[2]} uuid ${uuid.n}/${ev[3]}`)
          else if (check && hashOf(fresh ?? snapshot(room)) !== ev[1]) fail(`event ${evIndex} (${lastKind}): state hash differs`)
          continue
        }
      }
      evIndex++
      fresh = undefined
      const before0 = state.phase, before1 = state.stageLevel, before2 = state.gameFinished
      const t0 = performance.now()
      runEvent(ev)
      timing.engineMs += performance.now() - t0
      timing.events++
      lastKind = ev[0] === "D" ? ev[1] as string : ev[0] as string
      const transition = before0 !== state.phase || before1 !== state.stageLevel || before2 !== state.gameFinished
      const command = ev[0] === "D" || ev[0] === "P" || ev[0] === "V" || ev[0] === "G" || ev[0] === "A"
      if (gz && (transition || command || traceWindow(evIndex))) {
        const t1 = performance.now()
        const cur = snapshot(room)
        const d = diff(prev, cur)
        prev = fresh = cur
        step++
        gz.write(JSON.stringify({ step, ev: evIndex, kind: transition && !command ? "phase" : lastKind, stage: state.stageLevel, phase: state.phase, rng: rng.match!.n, uuid: uuid.n, d }) + "\n")
        timing.snapshotMs += performance.now() - t1
      }
    }
    if (!footer?.end) fail("log has no footer")
    else {
      const final = snapshot(room)
      if (footer.events !== evIndex + 1) fail(`replayed ${evIndex + 1} events, log has ${footer.events}`)
      if (rng.match!.n !== footer.rng || uuid.n !== footer.uuid) fail(`final counters rng ${rng.match!.n}/${footer.rng} uuid ${uuid.n}/${footer.uuid}`)
      if (hashOf(final) !== footer.hash) {
        const ops = diff(footer.state, JSON.parse(JSON.stringify(final)))
        fail("final state differs from the recorder's end-of-game snapshot: " + JSON.stringify(ops.slice(0, 3)).slice(0, 600))
      }
      if (JSON.stringify(placements(room)) !== JSON.stringify(footer.placements)) fail("final placements differ")
      if (!state.gameFinished && !footer.incomplete) fail("game did not finish")
    }
  } catch (error) {
    fail(`event ${evIndex}: ${(error as Error).stack ?? error}`)
  } finally {
    globalThis.setTimeout = savedTimeout
    if (gz) {
      gz.write(JSON.stringify({ end: true, events: evIndex + 1, rng: rng.match!.n, uuid: uuid.n, placements: placements(room), ok: errors.length === 0, errors }) + "\n")
      writeFileSync(join(traceOut!, name + ".trace.jsonl.gz"), gzipSync(trace!.join(""), { level: 6 }))
    }
    clock.room = undefined
    await room.disconnect()
  }
  timing.steps = step
  timing.combatMs = combatMs - combat0
  timing.wallMs = performance.now() - wall0
  if (!quiet) {
    console.error(`${name}: ${errors.length ? "DIVERGED" : "ok"} events=${timing.events} steps=${step} engine=${(timing.engineMs / 1000).toFixed(2)}s (combat ${(timing.combatMs / 1000).toFixed(2)}s) ` +
      `snapshots=${(timing.snapshotMs / 1000).toFixed(2)}s wall=${(timing.wallMs / 1000).toFixed(2)}s`)
    for (const e of errors) console.error("  " + e)
  }
  return { name, ok: errors.length === 0, errors, steps: step, timing, placements: placements(room) }
}

function argument(name: string) {
  const prefix = "--" + name + "="
  return process.argv.find(a => a.startsWith(prefix))?.slice(prefix.length)
}

async function main() {
  const inputs = process.argv.slice(2).filter(a => !a.startsWith("--"))
  if (!inputs.length) throw new Error("usage: game-oracle.cjs <log.jsonl.gz | dir>... [--out=<dir>] [--no-trace] [--reverse] [--repeat=N]")
  let files = inputs.flatMap(input => statSync(input).isDirectory()
    ? readdirSync(input).filter(f => /\.log\.jsonl(\.gz)?$/.test(f)).sort().map(f => join(input, f)) : [input])
  if (process.argv.includes("--reverse")) files = files.reverse()
  const repeat = Number(argument("repeat") ?? 1)
  const traceDir = process.argv.includes("--no-trace") ? undefined : argument("out")
  if (traceDir) mkdirSync(traceDir, { recursive: true })
  const quiet = process.argv.includes("--quiet")
  const started = performance.now()
  const results: GameResult[] = []
  for (let r = 0; r < repeat; r++) for (const file of files) results.push(await replay(file, r === 0 ? traceDir : undefined, quiet, !process.argv.includes("--no-check")))
  const seconds = (performance.now() - started) / 1000
  const sum = (k: keyof Timing) => results.reduce((s, x) => s + x.timing[k], 0) / 1000
  const summary = {
    games: results.length, ok: results.filter(r => r.ok).length, seconds: +seconds.toFixed(2),
    gamesPerSecond: +(results.length / seconds).toFixed(3), engineSeconds: +sum("engineMs").toFixed(2),
    combatSeconds: +sum("combatMs").toFixed(2),
    snapshotSeconds: +sum("snapshotMs").toFixed(2), events: results.reduce((s, x) => s + x.timing.events, 0),
    diverged: results.filter(r => !r.ok).map(r => r.name),
  }
  console.log(JSON.stringify(summary))
  await server?.gracefullyShutdown(false).catch(() => {})
  process.exit(summary.ok === summary.games ? 0 : 1)
}

if (require.main === module) main().catch(error => { console.error(error); process.exit(1) })
