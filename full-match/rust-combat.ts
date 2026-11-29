// Planning-simulation backend for the lab planners (combat-lineup.ts, formation.ts).
//
//   PAC_RUST_COMBAT=1          run planner fights on the Rust combat engine (sim-rs/node/pac_sim.node)
//                              instead of engine.ts. Default off: experiments stay reproducible.
//   PAC_RUST_COMBAT_THREADS=n  threads per synchronous batch (default 1: self-play already runs one
//                              worker process per core). With n > 1 the planners also prefetch fights
//                              they may need (never changes a decision, only spends CPU).
//   PAC_RUST_COMBAT_COMPARE=1  validation: run every planner fight on both engines, record per-fight
//                              agreement, and re-run each planner decision on the other engine to record
//                              decision agreement. Decisions still follow PAC_RUST_COMBAT.
//   PAC_RUST_COMBAT_STATS=dir  write per-process counters (fights, fallbacks, agreement) to dir/<pid>.json
//   PAC_SIM_NODE=path          addon path. Otherwise the first existing of: <bundle or this file's dir>/
//                              {pac_sim.node, sim-rs/node/pac_sim.node, ../sim-rs/node/pac_sim.node},
//                              <cwd>/sim-rs/node/pac_sim.node. The resolved path is exported back to
//                              PAC_SIM_NODE so forked workers load the same file.
//
// Rust semantics follow the parity oracle (sim-rs/parity/oracle.ts), i.e. live-game semantics, which differ
// from engine.ts in three harness bugs (weather rocks dropped by updateSynergies, red player.team unset,
// no playerState). A Rust fight that reports `unsupported` features or an error is re-run on engine.ts.
//
// The FightCase mapping below mirrors sim-rs/node/engine-rs.ts (toFightCase / toMineSummary); it is copied so
// that the self-play bundle only needs full-match/ and the root .ts files (train-wave.py remote_bundle).
import { appendFileSync, existsSync, mkdirSync, writeFileSync } from "node:fs"
import { createRequire } from "node:module"
import { dirname, join, resolve } from "node:path"
import { fightSummary as tsFightSummary, TICK_MS } from "../engine"
import type { Scenario, Side } from "../types"

type FightOptions = { ghost?: boolean; life?: number; tickMs?: number }
export type FightSummary = ReturnType<typeof tsFightSummary>
export type FightJob = [player: Side, opponent: Side, seed: number, playerWasRed?: boolean,
  opponentKind?: "player" | "pve", options?: FightOptions]
type Engine = "ts" | "rust"

export const RUST_COMBAT = process.env.PAC_RUST_COMBAT === "1"
const COMPARE = process.env.PAC_RUST_COMBAT_COMPARE === "1"
const THREADS = Math.max(1, Number(process.env.PAC_RUST_COMBAT_THREADS) || 1)
const STATS_DIR = process.env.PAC_RUST_COMBAT_STATS
export const PRIMARY: Engine = RUST_COMBAT ? "rust" : "ts"
const USES_RUST = RUST_COMBAT || COMPARE
/** Speculative prefetch is only worth it when a batch runs on several threads. */
export const SPECULATE = USES_RUST && RUST_COMBAT && THREADS > 1

type Native = {
  chooseFormation?(requestJson: string): number | null
  chooseLineup?(requestJson: string): string | null
  runFight(caseJson: string, withTrace?: boolean): string
  runFightsSync?(casesJson: string[], threads?: number, withTrace?: boolean): string
}
let native: Native | undefined
function addon(): Native {
  if (native) return native
  const here = typeof __dirname === "string" ? __dirname : process.cwd()
  const candidates = process.env.PAC_SIM_NODE ? [resolve(process.env.PAC_SIM_NODE)] : [
    join(here, "pac_sim.node"), join(here, "sim-rs/node/pac_sim.node"), join(here, "../sim-rs/node/pac_sim.node"),
    join(process.cwd(), "sim-rs/node/pac_sim.node"),
  ]
  const path = candidates.find(existsSync)
  if (!path) throw new Error("PAC_RUST_COMBAT: Rust addon not found (build: sh sim-rs/node/build.sh; or set PAC_SIM_NODE). Tried "
    + candidates.join(", "))
  native = createRequire(join(dirname(path), "noop.js"))(path) as Native
  process.env.PAC_SIM_NODE = path
  return native
}

// Depth-zero formation uses two scout fights per layout. Comparison mode retains
// the individual fight summaries for attribution against the TypeScript harness.
export function nativeFormation(scenario: Scenario, threats: Side[]): number | undefined {
  if (!RUST_COMBAT || COMPARE || THREADS !== 1 || threats.length !== 2) return undefined
  const native = addon()
  if (!native.chooseFormation) return undefined
  const request = JSON.stringify({ player: scenario.player, threats, stage: scenario.stage, rule: scenario.rule })
  const start = performance.now()
  const winner = native.chooseFormation(request)
  if (winner == null) return undefined
  stats.rustFights += 8
  stats.rustBatches++
  stats.rustMs += performance.now() - start
  return winner
}

type NativeLineupDecision = {
  fights: number
  proposals: { index: number; initialGain: number; confirmationGain: number }[]
}

// The one-thread fleet worker can score the entire lineup plan with one addon call.
// The caller builds deltas and consults live room legality only when that backend is available.
export function nativeLineup(request: () => unknown): NativeLineupDecision | undefined {
  if (!RUST_COMBAT || COMPARE || THREADS !== 1) return undefined
  const native = addon()
  if (!native.chooseLineup) return undefined
  const input = JSON.stringify(request())
  const start = performance.now()
  let result: string | null
  try { result = native.chooseLineup(input) }
  catch { return undefined }
  finally { stats.rustMs += performance.now() - start }
  if (result == null) return undefined
  const decision: NativeLineupDecision = JSON.parse(result)
  stats.rustFights += decision.fights
  stats.rustBatches++
  return decision
}

// ---- stats ---------------------------------------------------------------------------------------------
const stats = {
  pid: process.pid, primary: PRIMARY, compare: COMPARE, threads: THREADS,
  rustFights: 0, rustBatches: 0, rustMs: 0, tsFights: 0, tsMs: 0,
  fallbacks: 0, fallbackErrors: 0, unsupported: {} as Record<string, number>,
  // compare mode: per-fight agreement on fights both engines ran (rust supported, neither threw)
  pairs: 0, outcomeAgree: 0, hpSwingAgree: 0, hpSwingAbsDiff: 0, remainingAgree: 0, tsThrewRustOk: 0,
  confusion: {} as Record<string, number>,
  // compare mode: planner decisions re-run on the other engine (only calls that ran at least one fight)
  decisions: {} as Record<string, { calls: number; agree: number; examples: string[] }>,
}
let disagreements = 0
let statsHooked = false
function hookStats() {
  if (statsHooked || !STATS_DIR) return
  statsHooked = true
  const dump = () => {
    try {
      mkdirSync(STATS_DIR, { recursive: true })
      writeFileSync(join(STATS_DIR, `${process.pid}.json`), JSON.stringify(stats) + "\n")
    } catch { /* stats are best effort */ }
  }
  process.on("exit", dump)
  // Self-play pools stop workers with SIGTERM; keep the default exit after writing.
  process.once("SIGTERM", () => { dump(); process.exit(143) })
  setInterval(dump, 5000).unref()
}
export function planningSimStats() { return stats }

// ---- mapping (mirrors sim-rs/node/engine-rs.ts) -------------------------------------------------------------
type BlueSummary = {
  outcome: "win" | "loss" | "draw"; weather: string; seconds: number; hpSwing: number; remaining: [number, number]
  ticks: number; roundDamage: [number, number]; unsupported: string[]; error?: string
}
function toFightCase(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed = false,
  opponentKind: "player" | "pve" = "player", options?: FightOptions) {
  const mineIsRed = opponentKind === "player" && playerWasRed
  const mine: Side = options?.life === undefined ? player
    : { ...player, playerState: { ...((player as any).playerState ?? {}), life: options.life } } as Side
  return {
    mineIsRed,
    fc: {
      id: scenario.id ?? "fight", stage: scenario.stage, seed,
      blue: mineIsRed ? opponent : mine, red: mineIsRed ? mine : opponent,
      pve: opponentKind === "pve", ghost: !!options?.ghost, rule: scenario.rule ?? null, tickMs: options?.tickMs ?? TICK_MS,
    },
  }
}
function toMineSummary(s: BlueSummary, mineIsRed: boolean, stage: number): FightSummary {
  const flip = { win: "loss", loss: "win", draw: "draw" } as const
  const outcome = mineIsRed ? flip[s.outcome] : s.outcome
  const [mineDamage, theirDamage] = mineIsRed ? [s.roundDamage[1], s.roundDamage[0]] : [s.roundDamage[0], s.roundDamage[1]]
  const hpSwing = outcome === "win" ? mineDamage : outcome === "loss" ? -theirDamage : -Math.ceil(stage / 2)
  const remaining: [number, number] = mineIsRed ? [s.remaining[1], s.remaining[0]] : [s.remaining[0], s.remaining[1]]
  return { outcome, weather: s.weather, seconds: s.seconds, hpSwing, remaining }
}

// ---- fights ---------------------------------------------------------------------------------------------
type Settled = { summary: FightSummary } | { error: unknown }
type Entry = { ts?: Settled; rust?: Settled; rustRaw?: BlueSummary; compared?: boolean; job: FightJob }

function runTs(scenario: Scenario, job: FightJob): Settled {
  const start = performance.now()
  stats.tsFights++
  try { return { summary: tsFightSummary(scenario, ...job) } }
  catch (error) { return { error } }
  finally { stats.tsMs += performance.now() - start }
}

function runRustBatch(scenario: Scenario, jobs: FightJob[]): BlueSummary[] {
  const n = addon()
  const mapped = jobs.map(job => JSON.stringify(toFightCase(scenario, ...job).fc))
  const start = performance.now()
  stats.rustBatches++
  stats.rustFights += jobs.length
  try {
    if (n.runFightsSync && (jobs.length > 1 || THREADS > 1)) return JSON.parse(n.runFightsSync(mapped, THREADS))
    return mapped.map(fc => JSON.parse(n.runFight(fc)))
  } finally { stats.rustMs += performance.now() - start }
}

const same = (a: FightSummary, b: FightSummary) => a.outcome === b.outcome && a.hpSwing === b.hpSwing

/**
 * One planner invocation's fights. `fight` has engine.ts fightSummary's signature (minus the scenario, which is
 * fixed per invocation) and throws where it would throw. Results are cached by argument identity, so `prefetch`
 * can batch fights ahead of the unchanged decision logic.
 */
export class PlanningSims {
  private entries = new WeakMap<Side, WeakMap<Side, Map<string, Entry>>>()
  touched = false
  constructor(readonly scenario: Scenario, readonly engine: Engine = PRIMARY, private shared?: PlanningSims) {
    if (USES_RUST) hookStats()
    if (shared) this.entries = shared.entries
  }
  /** The same cache seen through another engine (compare mode's shadow decision). */
  view(engine: Engine) { return new PlanningSims(this.scenario, engine, this) }

  private entry(job: FightJob, create: boolean) {
    const [player, opponent, seed, red = false, kind = "player", options] = job
    let byOpponent = this.entries.get(player)
    if (!byOpponent) { if (!create) return; this.entries.set(player, byOpponent = new WeakMap()) }
    let byKey = byOpponent.get(opponent)
    if (!byKey) { if (!create) return; byOpponent.set(opponent, byKey = new Map()) }
    const key = `${seed}|${red}|${kind}|${options?.ghost ?? ""}|${options?.life ?? ""}|${options?.tickMs ?? ""}`
    let entry = byKey.get(key)
    if (!entry && create) byKey.set(key, entry = { job })
    return entry
  }

  /** Run the Rust side of these fights now, in one batch. A no-op on engine.ts unless comparing. */
  prefetch(jobs: FightJob[]) {
    if (!USES_RUST || this.engine === "ts" && !COMPARE) return
    const pending = [...new Set(jobs.map(job => this.entry(job, true)!))].filter(entry => !entry.rustRaw)
    if (!pending.length) return
    const out = runRustBatch(this.scenario, pending.map(entry => entry.job))
    pending.forEach((entry, i) => { entry.rustRaw = out[i] })
  }

  private rust(entry: Entry): Settled {
    if (entry.rust) return entry.rust
    const raw = entry.rustRaw ?? runRustBatch(this.scenario, [entry.job])[0]
    entry.rustRaw = raw
    if (raw.error || raw.unsupported?.length) {
      stats.fallbacks++
      if (raw.error) stats.fallbackErrors++
      for (const feature of raw.unsupported ?? []) stats.unsupported[feature] = (stats.unsupported[feature] ?? 0) + 1
      return entry.rust = entry.ts ??= runTs(this.scenario, entry.job)
    }
    return entry.rust = { summary: toMineSummary(raw, toFightCase(this.scenario, ...entry.job).mineIsRed, this.scenario.stage) }
  }

  fight(...job: FightJob): FightSummary {
    this.touched = true
    if (!USES_RUST) return tsFightSummary(this.scenario, ...job) // flag off: exactly the old call
    const entry = this.entry(job, true)!
    let settled: Settled
    if (COMPARE) {
      const rust = this.rust(entry)
      const ts = entry.ts ??= runTs(this.scenario, entry.job)
      if (!entry.compared) { entry.compared = true; this.compare(entry, ts, rust) }
      settled = this.engine === "rust" ? rust : ts
    } else settled = this.engine === "rust" ? this.rust(entry) : (entry.ts ??= runTs(this.scenario, entry.job))
    if ("error" in settled) throw settled.error
    return settled.summary
  }

  private compare(entry: Entry, ts: Settled, rust: Settled) {
    if (entry.rustRaw?.unsupported?.length || entry.rustRaw?.error) return // rust fell back to ts: identical by construction
    if ("error" in ts) { if (!("error" in rust)) stats.tsThrewRustOk++; return }
    if ("error" in rust) return
    const a = ts.summary, b = rust.summary
    stats.pairs++
    stats.outcomeAgree += Number(a.outcome === b.outcome)
    stats.hpSwingAgree += Number(a.hpSwing === b.hpSwing)
    stats.hpSwingAbsDiff += Math.abs(a.hpSwing - b.hpSwing)
    stats.remainingAgree += Number(a.remaining[0] === b.remaining[0] && a.remaining[1] === b.remaining[1])
    const cell = a.outcome + ">" + b.outcome
    stats.confusion[cell] = (stats.confusion[cell] ?? 0) + 1
    // Full inputs of disagreeing fights, for full-match/rust-combat-check.ts (oracle attribution).
    if (!same(a, b) && STATS_DIR && disagreements++ < 2000) {
      const { id, stage, rule } = this.scenario
      try {
        mkdirSync(STATS_DIR, { recursive: true })
        appendFileSync(join(STATS_DIR, `${process.pid}.disagree.jsonl`),
          JSON.stringify({ scenario: { id, stage, rule }, job: entry.job, ts: a, rust: b }) + "\n")
      } catch { /* best effort */ }
    }
  }
}

export const comparing = COMPARE

/** Compare mode: record whether a planner's decision on the other engine matches the decision made. */
export function recordDecision(planner: string, primary: string, shadow: string, ranFights: boolean) {
  if (!ranFights) return
  const record = stats.decisions[planner] ??= { calls: 0, agree: 0, examples: [] }
  record.calls++
  if (primary === shadow) record.agree++
  else if (record.examples.length < 10) record.examples.push(`${PRIMARY}: ${primary.slice(0, 300)} | other: ${shadow.slice(0, 300)}`)
}
