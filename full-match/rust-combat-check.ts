// Attributes planner-fight disagreements between engine.ts and the Rust engine (PAC_RUST_COMBAT_COMPARE=1 dumps,
// see rust-combat.ts):
//   port     Rust == the TS parity oracle (sim-rs/parity/oracle.ts: upstream Simulation under live-room semantics).
//   harness  engine.ts's simulateFight with each difference from the oracle harness switchable:
//              items  restore the Side's inventory after updateSynergies (engine.ts drops weather rocks, adds TMs)
//              team   set blue/red player.team like initializeFightingPhase (engine.ts leaves red at BLUE_TEAM)
//              ids    player ids blue/red and simulation id "parity" (engine.ts: player/opponent, "practice")
//              time   room.state.time counting down from FIGHTING_PHASE_DURATION (engine.ts: undefined, so
//                     Status.enrageDelay is NaN and units never enrage; no Zenith sun-stone heal)
//              uuid   deterministic randomUUID
//            and reports which single difference explains each disagreement.
// Usage: tsx --tsconfig tsconfig.full.json full-match/rust-combat-check.ts STATS_DIR [limit]
import { readdirSync, readFileSync } from "node:fs"
import { join } from "node:path"
import { webcrypto } from "node:crypto"
import { makePlayer, seededRandom } from "../engine"
import Simulation from "../.upstream/app/core/simulation"
import { GameMode } from "../.upstream/app/types/enum/Game"
import { Passive } from "../.upstream/app/types/enum/Passive"
import { FIGHTING_PHASE_DURATION } from "../.upstream/app/config"
import { getWeather } from "../.upstream/app/utils/weather"
import { runCase, type FightCase } from "../sim-rs/parity/oracle"
import { Team } from "../.upstream/app/types/enum/Game"
import type { Side } from "../types"

type Dump = { scenario: { id: string; stage: number; rule: string | null }; job: [Side, Side, number, boolean?, ("player" | "pve")?, { ghost?: boolean; life?: number; tickMs?: number }?]
  ts: { outcome: string; seconds: number; hpSwing: number }; rust: { outcome: string; seconds: number; hpSwing: number } }

const [directory, limitArg] = process.argv.slice(2)
const limit = Number(limitArg ?? 1e9)
const dumps: Dump[] = readdirSync(directory).filter(f => f.endsWith(".disagree.jsonl"))
  .flatMap(f => readFileSync(join(directory, f), "utf8").trim().split("\n").filter(Boolean).map(line => JSON.parse(line)))
  .slice(0, limit)

function oracle(d: Dump) {
  const [player, opponent, seed, red = false, kind = "player", options] = d.job
  const mineIsRed = kind === "player" && red
  const tickMs = options?.tickMs ?? 25
  const mine: Side = options?.life === undefined ? player : { ...player, playerState: { life: options.life } } as Side
  const fc: FightCase = { id: d.scenario.id, stage: d.scenario.stage, seed, blue: (mineIsRed ? opponent : mine) as any,
    red: (mineIsRed ? mine : opponent) as any, pve: kind === "pve", ghost: !!options?.ghost, rule: d.scenario.rule as any, tickMs }
  const t = runCase(fc, tickMs, false)
  const blueOutcome = t.winner === "blue" ? "win" : t.winner === "red" ? "loss" : "draw"
  const outcome = !mineIsRed ? blueOutcome : blueOutcome === "win" ? "loss" : blueOutcome === "loss" ? "win" : "draw"
  return { outcome, ticks: t.ticks, seconds: t.ticks * tickMs / 1000, error: t.error }
}

// engine.ts simulateFight with each harness difference from the oracle switchable (true = oracle behaviour).
type Toggles = { items: boolean; team: boolean; ids: boolean; time: boolean; uuid: boolean }
const ORACLE: Toggles = { items: true, team: true, ids: true, time: true, uuid: true }
const ENGINE: Toggles = { items: false, team: false, ids: false, time: false, uuid: false }
function harness(d: Dump, t: Toggles) {
  const [player, opponent, seed, red = false, kind = "player", options] = d.job
  const tickMs = options?.tickMs ?? 25
  let elapsed = 0, uuid = 0
  const timers: { at: number; run: () => void }[] = []
  const saved = { random: Math.random, now: Date.now, timeout: globalThis.setTimeout, uuid: (webcrypto as any).randomUUID }
  const schedule = (run: () => void, delay = 0) => timers.push({ at: elapsed + delay, run })
  const room: any = {
    state: { stageLevel: d.scenario.stage, gameMode: GameMode.RANKED, specialGameRule: d.scenario.rule, lightX: 3, lightY: 2,
      players: new Map(), shop: { magnetPull: () => null, pickFish: () => null }, ...(t.time ? { time: FIGHTING_PHASE_DURATION } : {}) },
    clients: [], clock: { setTimeout: schedule }, broadcast() {}, rankPlayers() {}, spawnOnBench() {}, checkEvolutionsAfterPokemonAcquired() {},
    computeRoundDamage: (team: Map<string, any>, stage: number) =>
      Math.ceil(stage / 2) + [...team.values()].filter(p => !p.isSpawn && p.passive !== Passive.INANIMATE).length,
  }
  Math.random = seededRandom(seed)
  Date.now = () => 1_800_000_000_000 + elapsed
  globalThis.setTimeout = schedule as unknown as typeof setTimeout
  if (t.uuid) { (webcrypto as any).randomUUID = () => "u" + String(++uuid).padStart(5, "0"); (globalThis.crypto as any).randomUUID = (webcrypto as any).randomUUID }
  try {
    const mineIsRed = kind === "player" && red
    const build = (side: Side, id: string) => {
      const p = makePlayer(side, id, room)
      if (t.items) { p.items.splice(0, p.items.length); p.items.push(...(side.items as any[])) }
      return p
    }
    const mineId = t.ids ? (mineIsRed ? "red" : "blue") : "player"
    const theirId = kind === "pve" ? "pve" : t.ids ? (mineIsRed ? "blue" : "red") : "opponent"
    const mine = build(player, mineId), theirs = build(opponent, theirId)
    if (options?.life !== undefined) mine.life = options.life
    if (options?.ghost) theirs.simulationId = ""
    room.state.players.set(mine.id, mine)
    if (kind === "player") room.state.players.set(theirs.id, theirs)
    const left = mineIsRed ? theirs : mine, right = mineIsRed ? mine : theirs
    if (t.team) { left.team = Team.BLUE_TEAM; if (kind === "player" && !options?.ghost) right.team = Team.RED_TEAM }
    const weather = getWeather(left, kind === "pve" ? null : right, right.board, options?.ghost)
    const sim = new Simulation(t.ids ? "parity" : "practice", room, left, right, d.scenario.stage, weather, options?.ghost)
    sim.start()
    let ticks = 0
    while (!sim.finished && elapsed < FIGHTING_PHASE_DURATION) {
      ticks++
      elapsed += tickMs
      if (t.time) room.state.time -= tickMs
      for (const timer of timers.filter(timer => timer.at <= elapsed)) { timers.splice(timers.indexOf(timer), 1); timer.run() }
      sim.update(tickMs)
    }
    const outcome = sim.winnerId === mine.id ? "win" : sim.winnerId === theirs.id ? "loss" : "draw"
    const mineTeam = mineIsRed ? sim.redTeam : sim.blueTeam, theirTeam = mineIsRed ? sim.blueTeam : sim.redTeam
    const hpSwing = outcome === "win" ? room.computeRoundDamage(mineTeam, d.scenario.stage)
      : -room.computeRoundDamage(outcome === "loss" ? theirTeam : new Map(), d.scenario.stage)
    return { outcome, seconds: elapsed / 1000, hpSwing }
  } catch (error) {
    return { outcome: "error", seconds: 0, hpSwing: 0, error }
  } finally {
    Math.random = saved.random; Date.now = saved.now; globalThis.setTimeout = saved.timeout
    ;(webcrypto as any).randomUUID = saved.uuid; (globalThis.crypto as any).randomUUID = saved.uuid
  }
}
type Brief = { outcome: string; seconds: number; hpSwing: number }
const sameFight = (a: Brief, b: Brief) => a.outcome === b.outcome && a.hpSwing === b.hpSwing && Math.abs(a.seconds - b.seconds) < 1e-9

const tally: Record<string, number> = {}
const bump = (key: string) => tally[key] = (tally[key] ?? 0) + 1
const unexplained: string[] = []
const keys = Object.keys(ORACLE) as (keyof Toggles)[]
for (const d of dumps) {
  bump("cases")
  if (d.ts.outcome !== d.rust.outcome) bump("outcomeDiffers")
  // 1. Is the Rust result the upstream result under live semantics? (the real parity oracle)
  const o = oracle(d)
  if (o.error) { bump("oracleError"); continue }
  const port = o.outcome === d.rust.outcome && Math.abs(o.seconds - d.rust.seconds) < 1e-9
  bump("port rust==oracle: " + port)
  // 2. Harness toggles. Sanity: engine.ts's harness reproduces engine.ts and the oracle's harness reproduces Rust.
  const engineHarness = harness(d, ENGINE), oracleHarness = harness(d, ORACLE)
  bump("harness engine==engine.ts: " + sameFight(engineHarness, d.ts))
  bump("harness oracle==rust: " + sameFight(oracleHarness, d.rust))
  // Which single engine.ts difference, put into the oracle harness, already yields engine.ts's result?
  const single = keys.filter(key => sameFight(harness(d, { ...ORACLE, [key]: false }), d.ts))
  bump("single engine.ts difference that reproduces engine.ts: " + (single.join("+") || "none"))
  // Which single fix, put into engine.ts's harness, already yields the Rust result?
  const fixes = keys.filter(key => sameFight(harness(d, { ...ENGINE, [key]: true }), d.rust))
  bump("single fix to engine.ts that reproduces rust: " + (fixes.join("+") || "none"))
  if ((!port || !single.length) && unexplained.length < 12) unexplained.push(`${d.scenario.id} stage ${d.scenario.stage} seed ${d.job[2]}`
    + ` red ${!!d.job[3]}: ts ${d.ts.outcome}/${d.ts.seconds}/${d.ts.hpSwing} rust ${d.rust.outcome}/${d.rust.seconds}/${d.rust.hpSwing}`
    + ` oracle ${o.outcome}/${o.seconds}`)
}
console.log(JSON.stringify(tally, null, 1))
for (const line of unexplained) console.log("  " + line)
