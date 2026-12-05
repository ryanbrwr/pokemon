// Shared by the recorder (recorder.ts, bundled with full-match/self-play.ts) and the replayer
// (game-oracle.ts): the determinism harness (Math.random streams with call counters, deterministic
// crypto.randomUUID, simulated Date.now), the canonical game-state snapshot, the snapshot diff, and
// the decision-log event codec. See README.md for the formats.
import { createHash, webcrypto } from "node:crypto"
import { ArraySchema, CollectionSchema, MapSchema, Schema, SetSchema } from "@colyseus/schema"
import * as GameCommands from "../../.full-upstream/app/rooms/commands/game-commands"

export const LOG_FORMAT = "pac-game-log/1"
export const TRACE_FORMAT = "pac-game-trace/1"
export const UPSTREAM_REV = "040c04ce"
export const BASE_NOW = 1_800_000_000_000

// ---------------------------------------------------------------------------------------------
// Math.random streams. Math.random becomes an accessor: assignments select a stream, reads return
// a counting wrapper of the selected stream. Saving `const r = Math.random` and restoring it later
// (as self-play and engine.ts do) round-trips through the wrapper.

export function seeded(seed: number) { // identical to full-match/self-play.ts seeded() and engine.ts seededRandom()
  return () => {
    seed = (seed + 0x6d2b79f5) | 0
    let n = Math.imul(seed ^ seed >>> 15, 1 | seed)
    n ^= n + Math.imul(n ^ n >>> 7, 61 | n)
    return ((n ^ n >>> 14) >>> 0) / 4294967296
  }
}

export type Stream = { fn: () => number; n: number; wrapper: () => number; id: number }
const byFn = new WeakMap<object, Stream>()
const byWrapper = new WeakMap<object, Stream>()
let streamIds = 0
function streamOf(fn: () => number): Stream {
  const wrapped = byWrapper.get(fn)
  if (wrapped) return wrapped
  let s = byFn.get(fn)
  if (s) return s
  const stream: Stream = {
    fn, n: 0, id: streamIds++,
    wrapper: () => {
      stream.n++
      const v = stream.fn()
      if (rng.capture && stream !== rng.match) rng.capture.push(v)
      return v
    },
  }
  byFn.set(fn, stream)
  byWrapper.set(stream.wrapper, stream)
  return stream
}
export const rng = {
  current: undefined as unknown as Stream,
  /** The lobby stream: `seeded(match.seed)`, the function selected when the room is created. */
  match: undefined as Stream | undefined,
  /** While set, draws from any stream other than `match` are appended (recorder, literal draws). */
  capture: null as number[] | null,
  /** Draws observed from a non-match stream while no event was running (policy-private streams). */
}
let installed = false
export function installHarness() {
  if (installed) return
  installed = true
  rng.current = streamOf(Math.random)
  Object.defineProperty(Math, "random", {
    configurable: true, enumerable: false,
    get: () => rng.current.wrapper,
    set: (fn: () => number) => { rng.current = streamOf(fn) },
  })
  // Deterministic ids, same shape as the combat oracle (sim-rs/parity/oracle.ts).
  const randomUUID = () => "u" + String(++uuid.n).padStart(5, "0")
  ;(webcrypto as any).randomUUID = randomUUID
  ;(globalThis.crypto as any).randomUUID = randomUUID
  // Simulated wall clock: BASE_NOW + room-clock milliseconds since the current fight started.
  // Matches the combat oracle (Date.now = BASE + elapsed fight time) for every interleaved fight.
  Date.now = () => clock.room ? BASE_NOW + clock.room.clock.currentTime - clock.fightStart : BASE_NOW
}
export const uuid = { n: 0 }
export const clock = { room: undefined as any, fightStart: 0 }
export function setStream(fn: () => number) { Math.random = fn }
export function matchCount() { return rng.match ? rng.match.n : 0 }

/** Copy of full-match/self-play.ts PAC_NO_SCHEMA_TRACKING handling, so the replayer can run in the same mode. */
export function applySchemaTracking(level: string | undefined) {
  if (level !== "1" && level !== "2") return
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const schema = require("@colyseus/schema")
  const tree = schema.ChangeTree.prototype
  tree.change = tree.indexedOperation = tree.operation = () => {}
  if (level !== "2") return
  const lean = new WeakMap<object, PropertyDescriptorMap>()
  schema.Schema.initialize = (instance: any) => {
    Object.defineProperty(instance, "~changes", { value: new schema.ChangeTree(instance), enumerable: false, writable: true })
    let descriptors = lean.get(instance.constructor)
    if (!descriptors) {
      descriptors = {}
      const metadata = instance.constructor[Symbol.metadata]
      const tracked = metadata?.["~descriptors"] ?? {}
      const primitive = new Set(Object.keys(metadata ?? {}).map(key => metadata![key])
        .filter((field: any) => typeof field?.type === "string").map((field: any) => field.name))
      for (const [name, descriptor] of Object.entries(tracked) as [string, PropertyDescriptor][]) {
        if (primitive.has(name)) {
          descriptors[name] = { value: undefined, writable: true, enumerable: descriptor.enumerable ?? false, configurable: true }
        } else if (!(name.startsWith("_") && primitive.has(name.slice(1)))) descriptors[name] = descriptor
      }
      lean.set(instance.constructor, descriptors)
    }
    Object.defineProperties(instance, descriptors)
  }
}

// ---------------------------------------------------------------------------------------------
// Commands and payloads.

const commandNames = new Map<unknown, string>()
export const commandClasses = new Map<string, new () => any>()
for (const [name, value] of Object.entries(GameCommands)) {
  if (typeof value === "function" && /Command$/.test(name)) {
    commandNames.set(value, name)
    commandClasses.set(name, value as any)
  }
}
export function commandName(command: object): string {
  const name = commandNames.get(command.constructor)
  if (!name) throw new Error("Unregistered command class " + command.constructor.name)
  return name
}
/** Payloads are plain data except the fake colyseus client the lab passes ({auth:{uid}, send(){}}). */
export function encodePayload(payload: unknown): unknown {
  if (payload === undefined) return null
  if (payload === null || typeof payload !== "object") return payload
  const p = payload as Record<string, any>
  if (typeof p.send === "function" && p.auth) return { $client: p.auth.uid }
  if (Array.isArray(p)) return p.map(encodePayload)
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(p)) if (typeof v !== "function") out[k] = encodePayload(v)
  return out
}
export function decodePayload(payload: unknown): unknown {
  if (payload === null || typeof payload !== "object") return payload ?? undefined
  if (Array.isArray(payload)) return payload.map(decodePayload)
  const p = payload as Record<string, any>
  if ("$client" in p) return { auth: { uid: p.$client }, send() {} }
  const out: Record<string, unknown> = {}
  for (const [k, v] of Object.entries(p)) out[k] = decodePayload(v)
  return out
}

// ---------------------------------------------------------------------------------------------
// Event codec. Events are JSON arrays; see README.md "Decision log".
export type Event = (string | number | boolean | null | unknown[] | Record<string, unknown>)[]

/** Collapses runs of a repeated block of 1 or 2 events into ["*", count, [block...]]. */
export function compress(events: Event[]): Event[] {
  const out: Event[] = []
  const keys = events.map(e => JSON.stringify(e))
  const same = (a: number, b: number) => keys[a] === keys[b]
  let i = 0
  while (i < events.length) {
    let best = 1, bestPeriod = 1
    for (const period of [1, 2]) {
      if (i + 2 * period > events.length) continue
      let reps = 1
      while (i + (reps + 1) * period <= events.length &&
        Array.from({ length: period }, (_, k) => k).every(k => same(i + reps * period + k, i + k))) reps++
      if (reps * period > best * bestPeriod && reps > 1) { best = reps; bestPeriod = period }
    }
    if (best > 1) {
      out.push(["*", best, events.slice(i, i + bestPeriod)])
      i += best * bestPeriod
    } else out.push(events[i++])
  }
  return out
}
export function* expand(events: Iterable<Event>): Generator<Event> {
  for (const e of events) {
    if (e[0] === "*") {
      const block = e[2] as Event[]
      for (let r = 0; r < (e[1] as number); r++) for (const b of block) yield b
    } else yield e
  }
}

// ---------------------------------------------------------------------------------------------
// Canonical snapshot. Generic over colyseus schema objects with a few exclusions; maps become
// objects (insertion order is part of the state), sets/arrays become arrays.

const num = (v: number) => Number.isFinite(v) ? (Object.is(v, -0) ? "-0" : v) : Number.isNaN(v) ? "NaN" : v > 0 ? "Inf" : "-Inf"
const SKIP_KEYS = new Set(["simulation", "room", "state", "refToBoardPokemon", "player"])

export function canon(v: any, stack: any[] = []): any {
  if (v === undefined || v === null) return null
  switch (typeof v) {
    case "number": return num(v)
    case "string": case "boolean": return v
    case "bigint": return String(v)
    case "function": case "symbol": return undefined
  }
  if (stack.includes(v)) throw new Error("cycle in canonical snapshot at " + v.constructor?.name)
  stack.push(v)
  try {
    if (v instanceof MapSchema || v instanceof Map) {
      const out: Record<string, unknown> = {}
      for (const [k, x] of v.entries()) out[String(k)] = canon(x, stack)
      return out
    }
    // instanceof also catches collection subclasses whose names do not end in "Schema" (v7 Effects extends SetSchema).
    if (Array.isArray(v) || v instanceof Set || v instanceof SetSchema || v instanceof ArraySchema || v instanceof CollectionSchema ||
        typeof v.values === "function" && typeof v.forEach === "function" &&
        (v.constructor?.name ?? "").match(/Schema$/) && !(v instanceof Schema)) {
      const out: unknown[] = []
      for (const x of v.values()) out.push(canon(x, stack))
      return out
    }
    const out: Record<string, unknown> = {}
    for (const k of fieldNames(v)) {
      if (SKIP_KEYS.has(k)) continue
      let x
      try { x = v[k] } catch { continue }
      if (typeof x === "function") continue
      out[k] = canon(x, stack)
    }
    return out
  } finally { stack.pop() }
}
const fieldCache = new WeakMap<object, string[]>()
function fieldNames(v: any): string[] {
  const keys = new Set<string>()
  const ctor = v.constructor
  if (ctor && v instanceof Schema) {
    let names = fieldCache.get(ctor)
    if (!names) {
      names = []
      const meta = ctor[Symbol.metadata]
      if (meta) for (const k of Object.keys(meta)) if (/^\d+$/.test(k) && meta[k]?.name) names.push(meta[k].name)
      fieldCache.set(ctor, names)
    }
    for (const n of names) keys.add(n)
  }
  for (const k of Object.keys(v)) if (!k.startsWith("~") && !k.startsWith("$")) keys.add(k)
  return [...keys]
}

/** Run-length encoding of an order-sensitive pool array: [[name, run], ...]. */
function rle(pool: string[]) {
  const out: [string, number][] = []
  for (const name of pool) {
    const last = out[out.length - 1]
    if (last && last[0] === name) last[1]++
    else out.push([name, 1])
  }
  return out
}

const GAME_STATE_SKIP = new Set(["players", "simulations", "botManager", "shop", "startTime", "endTime", "name", "preparationId", "spectators", "afterGameId", "noElo"])

export function snapshot(room: any) {
  const s = room.state
  const top: Record<string, unknown> = {}
  for (const k of fieldNames(s)) {
    if (GAME_STATE_SKIP.has(k)) continue
    const x = s[k]
    if (typeof x !== "function") top[k] = canon(x)
  }
  const shop = s.shop
  const simulations: Record<string, unknown> = {}
  s.simulations.forEach((sim: any, id: string) => {
    const team = (t: any) => [...t.values()].map((e: any) => [e.id, e.name, num(e.hp), num(e.shield), num(e.pp), e.positionX, e.positionY])
    simulations[id] = {
      bluePlayerId: sim.bluePlayerId ?? null, redPlayerId: sim.redPlayerId ?? null, started: !!sim.started,
      finished: !!sim.finished, winnerId: sim.winnerId ?? "", weather: sim.weather, isGhostBattle: !!sim.isGhostBattle,
      stageLevel: sim.stageLevel, blue: team(sim.blueTeam), red: team(sim.redTeam),
    }
  })
  const mg = room.miniGame
  const bodies: Record<string, unknown> = {}
  mg?.bodies?.forEach((b: any, id: string) => {
    bodies[id] = [num(b.position.x), num(b.position.y), num(b.velocity.x), num(b.velocity.y), num(b.angle), num(b.angularVelocity), b.collisionFilter?.mask ?? null]
  })
  return {
    state: top,
    shop: { common: rle(shop.commonPool), uncommon: rle(shop.uncommonPool), rare: rle(shop.rarePool), epic: rle(shop.epicPool), ultra: rle(shop.ultraPool) },
    players: canon(s.players),
    simulations,
    miniGame: mg ? {
      timeElapsed: num(mg.timeElapsed), centerX: num(mg.centerX), centerY: num(mg.centerY), rotationDirection: num(mg.rotationDirection),
      symbolsByPortal: Object.fromEntries([...(mg.symbolsByPortal ?? new Map()).entries()].map(([k, list]: any) => [k, list.map((x: any) => x.id)])),
      alivePlayers: (mg.alivePlayers ?? []).map((p: any) => p.id),
      bodies,
    } : null,
  }
}

export function hashOf(value: unknown) {
  return createHash("sha1").update(JSON.stringify(value)).digest("hex").slice(0, 16)
}

/** Placements as the lab reports them: [id, rank, alive, life] per seat in seat order. */
export function placements(room: any) {
  return [...room.state.players.values()].map((p: any) => [p.id, p.rank, p.alive, p.life])
}

// ---------------------------------------------------------------------------------------------
// Snapshot diff: ops are ["s", path, value] (set/insert at the end of an object) and ["d", path].
export type Op = ["s", (string | number)[], unknown] | ["d", (string | number)[]]
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v)

export function diff(a: unknown, b: unknown, path: (string | number)[] = [], ops: Op[] = []): Op[] {
  if (a === b) return ops
  if (isObj(a) && isObj(b)) {
    const ak = Object.keys(a), bk = Object.keys(b)
    const kept = ak.filter(k => k in b)
    const keptInB = bk.filter(k => k in a)
    // New keys must come after every kept key, and kept keys must keep their order, else replace.
    const firstNew = bk.findIndex(k => !(k in a))
    const lastKept = bk.length - 1 - [...bk].reverse().findIndex(k => k in a)
    if (kept.some((k, i) => k !== keptInB[i]) || (firstNew >= 0 && kept.length && firstNew < lastKept)) {
      ops.push(["s", path, b])
      return ops
    }
    for (const k of ak) if (!(k in b)) ops.push(["d", [...path, k]])
    for (const k of bk) {
      if (k in a) diff(a[k], b[k], [...path, k], ops)
      else ops.push(["s", [...path, k], b[k]])
    }
    return ops
  }
  if (Array.isArray(a) && Array.isArray(b) && a.length === b.length) {
    // Small arrays of primitives are replaced whole: cheaper to read than per-index ops.
    if (a.length <= 8 && a.every(x => typeof x !== "object" || x === null)) {
      if (a.some((x, i) => x !== b[i])) ops.push(["s", path, b])
      return ops
    }
    for (let i = 0; i < a.length; i++) diff(a[i], b[i], [...path, i], ops)
    return ops
  }
  ops.push(["s", path, b])
  return ops
}
