// Native headless room backend for the self-play worker. Policies still use their normal
// room methods and retain references to players and board models across synchronous commands.
import { existsSync, readFileSync } from "node:fs"
import { resolve } from "node:path"
import { gunzipSync } from "node:zlib"
import { createHash } from "node:crypto"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import type { TrainingRoom } from "./room"

type Fields = Record<string, any>
export type NativeSeat = {
  id: string
  name: string
  avatar: string
  elo: number
  role: string
  rank: number
  isBot: boolean
}
type Engine = {
  step(line: string): string | null
  stepWithRandom(line: string, stream: string): string
  grant(player: string, changes: string): void
  policyPatch(seat?: string): string
  policyState(): string
  timedOptions(): string
  nextTimerDelay(): number | null
  random(): number
  nextUuid(): string
  status(): string
  snapshot(): string
}

type Random = () => number
type RandomState =
  | { kind: "seed"; state: number }
  | { kind: "phase"; future: number; primary: number | null; states: Record<string, number> }
type RandomOwner = { read(main: Random): RandomState; write(state: RandomState): void }
const randomOwners = new WeakMap<Random, RandomOwner>()

// Register the already-existing seed variable; policy and engine resume the same stream.
export function trackPolicySeed(draw: Random, read: () => number, write: (seed: number) => void): Random {
  if (process.env.PAC_RUST_GAME === "1")
    randomOwners.set(draw, {
      read: () => ({ kind: "seed", state: read() | 0 }),
      write: (state) => {
        if (state.kind === "seed") write(state.state)
      },
    })
  return draw
}

// port of SelfPlayRoom.choose: fork deterministic futures by stage and phase.
export function phasePolicyRandom(
  key: () => number,
  future: number,
  rootKey: number,
  root: Random,
  seeded: (seed: number) => Random,
): Random {
  const streams = new Map<number, Random>([[rootKey, root]])
  const forKey = (k: number) => {
    const current = streams.get(k)
    if (current) return current
    const stream = seeded(future ^ Math.imul(k + 1, 0x9e3779b1))
    streams.set(k, stream)
    return stream
  }
  const draw = () => forKey(key())()
  if (process.env.PAC_RUST_GAME === "1")
    randomOwners.set(draw, {
      read(main) {
        let primary: number | null = null
        const states: Record<string, number> = {}
        for (const [k, rng] of streams) {
          if (rng === main) primary = k
          else {
            const state = randomOwners.get(rng)?.read(main)
            if (state?.kind !== "seed")
              throw Error("Native phase-aligned search requires a seeded child stream")
            states[k] = state.state
          }
        }
        return { kind: "phase", future: future | 0, primary, states }
      },
      write(result) {
        if (result.kind !== "phase")
          throw Error("Native phase-aligned search returned a different stream kind")
        for (const [k, state] of Object.entries(result.states))
          randomOwners.get(forKey(Number(k)))!.write({ kind: "seed", state })
      },
    })
  return draw
}

export type PolicyGrant = {
  life: number
  items: string[]
  level: boolean
  gold: number
  rolls: number
  xp: number
}

function projectMap(
  current: Map<string, any> | undefined,
  input: Fields,
  project: (current: any, data: any) => any,
) {
  const map = current ?? new Map()
  const entries = Object.entries(input).map(([key, value]) => [key, project(map.get(key), value)] as const)
  map.clear()
  for (const [key, value] of entries) map.set(key, value)
  return map
}
function model(current: Fields = {}, data: Fields) {
  for (const [key, value] of Object.entries(data)) {
    if (key === "items" || key === "dishes" || key === "types") {
      const set: Set<any> = current[key] ?? new Set()
      set.clear()
      for (const item of value) set.add(item)
      current[key] = set
    } else current[key] = value
  }
  return current
}
function player(current: Fields | undefined, data: Fields) {
  const p = current ?? {
    getPokemonAt(x: number, y: number) {
      for (const unit of this.board.values()) if (unit.positionX === x && unit.positionY === y) return unit
    },
  }
  for (const [key, value] of Object.entries(data)) {
    if (key === "board") p.board = projectMap(p.board, value, model)
    else if (["synergies", "bonusSynergies", "opponents", "wanderers", "pokemonCustoms"].includes(key)) {
      p[key] = projectMap(p[key], value, (_, v) => v)
      if (key === "synergies") p[key].toMap = () => new Map(p[key])
    } else if (key === "experienceManager") {
      p[key] = Object.assign(
        p[key] ?? {
          canLevelUp() {
            return this.level < this.maxLevel
          },
        },
        value,
      )
    } else if (Array.isArray(value)) {
      p[key] ??= []
      p[key].splice(0, p[key].length, ...value)
    } else p[key] = value
  }
  return p
}

function encodePayload(value: any): any {
  if (value === null || typeof value !== "object") return value
  if (typeof value.send === "function" && value.auth) return { $client: value.auth.uid }
  if (Array.isArray(value)) return value.map(encodePayload)
  return Object.fromEntries(
    Object.entries(value)
      .filter(([, v]) => typeof v !== "function")
      .map(([k, v]) => [k, encodePayload(v)]),
  )
}

class DecisionAudit {
  actions: any[][] = []
  index = 0
  hasGrantEvents = false
  footer: Fields
  ready: Fields
  seasonalDeerling: string
  constructor(path: string) {
    const lines = gunzipSync(readFileSync(path)).toString("utf8").trim().split("\n")
    this.footer = JSON.parse(lines.pop()!)
    const header = JSON.parse(lines[0])
    this.ready = header.ready
    // The earlier corpus predates recording this environment-dependent input.
    this.seasonalDeerling = header.seasonalDeerling ?? "DEERLING_AUTUMN"
    for (const line of lines.slice(1)) this.append(JSON.parse(line))
  }
  verifyReady(engine: Engine) {
    const status = JSON.parse(engine.status())
    const hash = createHash("sha1")
      .update(JSON.stringify(JSON.parse(engine.snapshot())))
      .digest("hex")
      .slice(0, 16)
    if (status.rng !== this.ready.rng || status.uuid !== this.ready.uuid || hash !== this.ready.hash)
      throw Error("Native self-play room creation differs from the recorded TS room")
  }
  private append(ev: any[]) {
    if (ev[0] === "*") {
      for (let i = 0; i < ev[1]; i++) for (const inner of ev[2]) this.append(inner)
    } else if (["D", "P", "V", "G"].includes(ev[0])) {
      this.actions.push(ev)
      if (ev[0] === "G") this.hasGrantEvents = true
    }
  }
  compare(ev: any[]) {
    const expected = this.actions[this.index++]
    if (JSON.stringify(ev) !== JSON.stringify(expected)) {
      throw Error(
        `Rust self-play action ${this.index}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(ev)}`,
      )
    }
  }
  finish(engine: Engine) {
    const status = JSON.parse(engine.status())
    const hash = createHash("sha1")
      .update(JSON.stringify(JSON.parse(engine.snapshot())))
      .digest("hex")
      .slice(0, 16)
    if (
      this.index !== this.actions.length ||
      hash !== this.footer.hash ||
      status.rng !== this.footer.rng ||
      status.uuid !== this.footer.uuid
    )
      throw Error(
        `Rust self-play footer differs after ${this.index}/${this.actions.length} actions: ${JSON.stringify({ hash, ...status })}`,
      )
    console.error(`Rust self-play verified ${this.index} decisions and final state ${hash}`)
  }
}

export class RustGameRoom {
  private engine: Engine
  private readonly primaryRandom = () => this.engine.random()
  private state: Fields = { players: new Map() }
  private audit?: DecisionAudit
  private readonly oldUuid = globalThis.crypto.randomUUID
  private failure?: Error

  constructor(
    private room: TrainingRoom,
    seed: number,
    entrants: string[],
    seats: NativeSeat[],
  ) {
    const path =
      process.env.PAC_SIM_NODE ??
      [resolve("sim-rs/node/pac_sim.node"), resolve(__dirname, "../sim-rs/node/pac_sim.node")].find(
        existsSync,
      )
    if (!path) throw Error("Rust game addon missing; build sim-rs/node/build.sh or set PAC_SIM_NODE")
    const { GameHandle } = require(resolve(path))
    const dir = process.env.PAC_RUST_GAME_VERIFY_DIR
    if (dir)
      this.audit = new DecisionAudit(
        resolve(dir, seed + "-" + entrants.map((id) => id[0]).join("") + ".log.jsonl.gz"),
      )
    this.engine = new GameHandle(
      JSON.stringify({ seed, seats, seasonalDeerling: this.audit?.seasonalDeerling }),
    )
    this.audit?.verifyReady(this.engine)
    this.refresh()
    room.state = this.state as typeof room.state
    const self = this
    room.dispatcher = {
      dispatch(command: any, payload: any) {
        const cmd = command.constructor.name.replace(/\d+$/, "")
        const seat = typeof payload === "string" ? payload : (payload.playerId ?? payload.client?.auth?.uid)
        self.action(
          ["D", cmd, encodePayload(payload)],
          { t: "cmd", cmd, player: seat, payload: payload.detail ?? payload },
          seat,
        )
      },
    } as typeof room.dispatcher
    room.miniGame = {
      applyVector: (id, x, y) => this.action(["V", id, x, y], { t: "vector", player: id, x, y }),
    } as typeof room.miniGame
  }
  activatePolicySources() {
    Math.random = this.primaryRandom
    globalThis.crypto.randomUUID = (() => this.engine.nextUuid()) as typeof crypto.randomUUID
  }

  private step(line: string) {
    const active = Math.random
    if (active === this.primaryRandom) return this.engine.step(line)
    const owner = randomOwners.get(active)
    if (!owner)
      throw Error("Native self-play cannot run under an unregistered policy Math.random replacement")
    const result = JSON.parse(
      this.engine.stepWithRandom(line, JSON.stringify(owner.read(this.primaryRandom))),
    )
    owner.write(result.stream)
    return result.observation === null ? null : JSON.stringify(result.observation)
  }
  grant(id: string, changes: PolicyGrant) {
    if (this.audit?.hasGrantEvents) this.audit.compare(["G", id, changes])
    this.engine.grant(id, JSON.stringify(changes))
    this.refresh(id)
  }
  private refresh(seat?: string) {
    const patch = JSON.parse(this.engine.policyPatch(seat))
    if (patch.state) this.updateState(patch.state)
    for (const [id, changes] of Object.entries<any>(patch.players)) {
      const p = player(this.state.players.get(id), changes.fields ?? {})
      for (const name of changes.removed ?? []) delete p[name]
      const board: Map<string, Fields> = (p.board ??= new Map())
      for (const [key, unit] of Object.entries<any>(changes.units ?? {}))
        board.set(key, model(board.get(key), unit))
      if (changes.boardOrder) {
        const ordered = changes.boardOrder.map((key: string) => [key, board.get(key)])
        board.clear()
        for (const [key, unit] of ordered) board.set(key, unit)
      }
      this.state.players.set(id, p)
    }
  }
  private updateState(state: Fields) {
    for (const [key, value] of Object.entries<any>(state)) {
      if (["avatars", "floatingItems", "portals", "symbols"].includes(key))
        this.state[key] = projectMap(this.state[key], value, (old, v) => Object.assign(old ?? {}, v))
      else this.state[key] = value
    }
  }
  refreshFightOptions(seats: ReadonlyArray<readonly [string, string]>) {
    if (!seats.length) return
    const options = JSON.parse(this.engine.timedOptions())
    if (seats.some(([id, previous]) => JSON.stringify(options[id]) !== previous)) this.refresh()
  }
  nextTimerDelay() {
    return this.engine.nextTimerDelay() ?? Infinity
  }
  advanceClock(dt: number) {
    this.step(JSON.stringify({ t: "time", value: this.state.time }))
    this.step(JSON.stringify({ t: "clock", dt }))
    this.refresh()
  }
  private action(event: any[], step: Fields, seat?: string) {
    if (this.failure) throw this.failure
    try {
      this.audit?.compare(event)
      this.step(JSON.stringify(step))
      if (seat !== undefined) this.refresh(seat)
      else this.updateState(JSON.parse(this.engine.policyState()))
    } catch (e) {
      this.failure = e as Error
      throw e
    }
  }
  pick(id: string, choice: string, index: number, bypass: boolean) {
    // Some auto-picks allow a full bench. Recorded P events carry this upstream argument.
    if (bypass) {
      const event = ["P", id, choice, index, true]
      this.audit?.compare(event)
      this.step(JSON.stringify(event))
      this.refresh(id)
    } else
      this.action(["P", id, choice, index, false], { t: "choice", player: id, choiceId: choice, index }, id)
  }
  tick(dt: number) {
    if (this.failure) throw this.failure
    const room = this.room
    const result = JSON.parse(
      this.step(
        JSON.stringify({
          t: "fleetTick",
          dt,
          fastFight: room.fastFight,
          requestedAdvance: room.requestedAdvance,
          townTicks: room.townTicks,
        }),
      )!,
    )
    room.townTicks = result.townTicks
    room.requestedAdvance = false
    if (result.transition) room.transition++
    if (result.transition) this.refresh()
    else if (this.state.phase === GamePhaseState.TOWN) this.updateState(JSON.parse(this.engine.policyState()))
    else
      Object.assign(this.state, {
        time: result.time,
        phase: result.phase,
        stageLevel: result.stage,
        simulationPaused: result.paused,
        gameFinished: result.gameFinished,
      })
  }
  finish() {
    const status = JSON.parse(this.engine.status())
    if (this.failure) throw this.failure
    if (status.unsupported.length) throw Error("Rust self-play reached " + status.unsupported.join(", "))
    this.audit?.finish(this.engine)
  }
  dispose() {
    globalThis.crypto.randomUUID = this.oldUuid
  }
}
