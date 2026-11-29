// Drop-in replacement for engine.ts `fightSummary`, backed by the Rust engine (sim-rs/node/pac_sim.node).
//
//   import { fightSummary } from "./sim-rs/node/engine-rs"   // instead of "./engine"
//
// Semantics follow parity/oracle.ts runCase (the live-room harness): player.items restored from the
// Side, optional side.playerState applied, team assignment like initializeFightingPhase,
// room.state.time counting down, 25 ms default tick. Extra fields on the result: `unsupported`
// (unported features the fight touched; [] = bit-exact with upstream) and `ticks`.
// Build the addon first: sh sim-rs/node/build.sh
import { createRequire } from "node:module"
import { join } from "node:path"
import type { Scenario, Side } from "../../types"

const nativeRequire = createRequire(__filename)
const native: {
  runFight(caseJson: string, withTrace?: boolean): string
  runFights(casesJson: string[], threads?: number, withTrace?: boolean): Promise<string>
} = nativeRequire(process.env.PAC_SIM_NODE ?? join(__dirname, "pac_sim.node"))

export const TICK_MS = 25
type FightOptions = { ghost?: boolean; life?: number; tickMs?: number }
export type FightSummary = {
  outcome: "win" | "loss" | "draw"
  weather: string
  seconds: number
  hpSwing: number
  remaining: [number, number]
}
export type RustFightSummary = FightSummary & { ticks: number; unsupported: string[]; trace?: unknown; error?: string }

/** Raw engine summary (blue's point of view) for one oracle-format FightCase. */
export type BlueSummary = {
  id: string
  outcome: "win" | "loss" | "draw"
  weather: string
  seconds: number
  hpSwing: number
  remaining: [number, number]
  ticks: number
  roundDamage: [number, number]
  unsupported: string[]
  trace?: unknown
  error?: string
}

export type FightCase = {
  id: string
  stage: number
  seed: number
  blue: Side & { playerState?: Record<string, unknown> }
  red: Side & { playerState?: Record<string, unknown> }
  pve?: boolean
  ghost?: boolean
  rule?: string | null
  tickMs?: number
}

export function runFight(fc: FightCase, withTrace = false): BlueSummary {
  return JSON.parse(native.runFight(JSON.stringify(fc), withTrace))
}

export async function runFights(cases: FightCase[], threads?: number, withTrace = false): Promise<BlueSummary[]> {
  return JSON.parse(await native.runFights(cases.map((c) => JSON.stringify(c)), threads, withTrace))
}

/** Map engine.ts fightSummary arguments onto an oracle FightCase. */
export function toFightCase(scenario: Pick<Scenario, "stage" | "rule"> & { id?: string }, player: Side, opponent: Side, seed: number,
  playerWasRed = false, opponentKind: "player" | "pve" = "player", options?: FightOptions) {
  const mineIsRed = opponentKind === "player" && playerWasRed
  const withLife = (side: Side): Side => options?.life === undefined ? side
    : { ...side, playerState: { ...((side as any).playerState ?? {}), life: options.life } } as Side
  const mine = withLife(player)
  const fc: FightCase = {
    id: scenario.id ?? "fight",
    stage: scenario.stage,
    seed,
    blue: mineIsRed ? opponent : mine,
    red: mineIsRed ? mine : opponent,
    pve: opponentKind === "pve",
    ghost: !!options?.ghost,
    rule: scenario.rule ?? null,
    tickMs: options?.tickMs ?? TICK_MS,
  }
  return { fc, mineIsRed }
}

/** Convert a blue-view engine summary to the caller's ("mine") point of view, like engine.ts. */
export function toMineSummary(s: BlueSummary, mineIsRed: boolean, stage: number): RustFightSummary {
  const flip = { win: "loss", loss: "win", draw: "draw" } as const
  const outcome = mineIsRed ? flip[s.outcome] : s.outcome
  const [mineDamage, theirDamage] = mineIsRed ? [s.roundDamage[1], s.roundDamage[0]] : [s.roundDamage[0], s.roundDamage[1]]
  const hpSwing = outcome === "win" ? mineDamage : outcome === "loss" ? -theirDamage : -Math.ceil(stage / 2)
  const remaining: [number, number] = mineIsRed ? [s.remaining[1], s.remaining[0]] : [s.remaining[0], s.remaining[1]]
  return { outcome, weather: s.weather, seconds: s.seconds, hpSwing, remaining, ticks: s.ticks, unsupported: s.unsupported,
    ...(s.trace ? { trace: s.trace } : {}), ...(s.error ? { error: s.error } : {}) }
}

/** Same signature/semantics as engine.ts fightSummary. */
export function fightSummary(scenario: Scenario, player: Side, opponent: Side, seed: number, playerWasRed = false,
  opponentKind: "player" | "pve" = "player", options?: FightOptions): RustFightSummary {
  const { fc, mineIsRed } = toFightCase(scenario, player, opponent, seed, playerWasRed, opponentKind, options)
  return toMineSummary(runFight(fc), mineIsRed, scenario.stage)
}

/** Batch variant: runs off the JS thread on `threads` workers. */
export async function fightSummaries(jobs: Parameters<typeof fightSummary>[], threads?: number): Promise<RustFightSummary[]> {
  const mapped = jobs.map(([scenario, player, opponent, seed, playerWasRed, opponentKind, options]) =>
    ({ ...toFightCase(scenario, player, opponent, seed, playerWasRed, opponentKind, options), stage: scenario.stage }))
  const out = await runFights(mapped.map((m) => m.fc), threads)
  return out.map((s, i) => toMineSummary(s, mapped[i].mineIsRed, mapped[i].stage))
}
