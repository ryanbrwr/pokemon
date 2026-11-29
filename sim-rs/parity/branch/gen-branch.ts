// Builds data/branch-cases.jsonl: fights that execute upstream combat branches the parity corpora
// (data/cases.jsonl + data/coverage-cases.jsonl) never execute, measured with V8 block coverage.
//
// Usage (from the lab root):
//   # once: baseline coverage of the two corpora (raw V8 profiles), cached as data/branch-baseline.json
//   NODE_V8_COVERAGE=<dirA> tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts sim-rs/parity/data/cases.jsonl /dev/null
//   NODE_V8_COVERAGE=<dirB> tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts sim-rs/parity/data/coverage-cases.jsonl /dev/null
//   tsx --tsconfig tsconfig.full.json sim-rs/parity/branch/gen-branch.ts --baseline-dirs=<dirA>,<dirB> [--fuzz-iters=6000] [--sweep-rounds=24]
//   # later runs reuse data/branch-baseline.json
//
// Method: every candidate fight runs in-process through the unchanged oracle (runCase) while the V8
// inspector collects precise block coverage; a candidate is kept when it executes a combat branch
// arm (branch-cov.ts) that neither the corpora nor an earlier kept case executed. Candidates come
// from (1) hand-built scenarios aimed at specific branches, (2) a sweep of every ability whose file
// still has unexecuted arms, (3) coverage-guided mutation of corpus fights and of kept cases.
// Everything is seeded, so the output is reproducible for a given time budget / iteration count.
import { Session } from "node:inspector"
import { readFileSync, writeFileSync, existsSync } from "node:fs"
import { join } from "node:path"
import { findSourceMap } from "node:module"

// ---- start precise coverage BEFORE any upstream module is compiled ----
const session = new Session()
session.connect()
function post<T = any>(method: string, params?: object): T {
  let out: any, err: any, done = false
  session.post(method, params ?? {}, (e: any, r: any) => { err = e; out = r; done = true })
  if (!done) throw new Error("inspector call was not synchronous: " + method)
  if (err) throw err
  return out
}
post("Profiler.enable")
post("Profiler.startPreciseCoverage", { callCount: true, detailed: true })

/* eslint-disable @typescript-eslint/no-var-requires */
const bc = require("./branch-cov") as typeof import("./branch-cov")
const { runCase } = require("../oracle") as typeof import("../oracle")
type FightCase = import("../oracle").FightCase
const { seededRandom } = require("../../../engine")
const { Pkm } = require("../../../.upstream/app/types/enum/Pokemon")
const { Ability } = require("../../../.upstream/app/types/enum/Ability")
const { Passive } = require("../../../.upstream/app/types/enum/Passive")
const { Synergy } = require("../../../.upstream/app/types/enum/Synergy")
const { Item, UnholdableItems, Berries, WeatherRocks, Dishes } = require("../../../.upstream/app/types/enum/Item")
const { SpecialGameRule } = require("../../../.upstream/app/types/enum/SpecialGameRule")
const PokemonFactory = require("../../../.upstream/app/models/pokemon-factory").default
const { AbilityStrategies } = require("../../../.upstream/app/core/abilities/abilities")
const { targetedCases } = require("./targeted") as typeof import("./targeted")

const here = __dirname
const data = join(here, "..", "data")
const args = Object.fromEntries(process.argv.slice(2).map(a => a.replace(/^--/, "").split("=")).map(([k, ...v]) => [k, v.join("=") || "1"]))
const random = seededRandom(Number(args.seed ?? 20261125))
const pick = <T>(xs: readonly T[]) => xs[Math.floor(random() * xs.length)]
const int = (lo: number, hi: number) => lo + Math.floor(random() * (hi - lo + 1))
const clone = <T>(x: T): T => JSON.parse(JSON.stringify(x))

// ---------- arms + baseline ----------
const baselinePath = join(data, "branch-baseline.json")
const baselineDirs = (args["baseline-dirs"] ?? "").split(",").filter(Boolean)
if (baselineDirs.length) bc.loadCoverageDirs(baselineDirs) // registers script geometry
const registerLoaded = () => {
  for (const f of bc.scopeFiles()) {
    const sm: any = findSourceMap(f)
    if (sm) bc.registerScript("file://" + f, { lineLengths: sm.lineLengths, data: sm.payload })
  }
}
registerLoaded()
const arms = bc.buildArms()
const key = (a: import("./branch-cov").Arm) => `${a.file}:${a.line}:${a.kind}:${a.start}`
let baseline: Set<string>
if (baselineDirs.length) {
  const counts = bc.loadCoverageDirs(baselineDirs)
  bc.evalArms(arms, counts)
  baseline = new Set(arms.filter(a => (a.count ?? 0) > 0).map(key))
  writeFileSync(baselinePath, JSON.stringify({ note: "branch arms executed by cases.jsonl + coverage-cases.jsonl (branch-cov.ts keys)", covered: [...baseline].sort() }))
} else {
  if (!existsSync(baselinePath)) throw new Error("no data/branch-baseline.json: pass --baseline-dirs")
  baseline = new Set(JSON.parse(readFileSync(baselinePath, "utf8")).covered)
}
const combat = arms.filter(a => a.tag === "")
const open = new Map<string, import("./branch-cov").Arm>() // combat arms nobody executed yet
for (const a of combat) if (!baseline.has(key(a))) open.set(key(a), a)
const openUrls = () => new Set([...open.values()].map(a => a.url))
console.error(`arms ${arms.length}, combat ${combat.length}, baseline-covered combat ${combat.filter(a => baseline.has(key(a))).length}, open ${open.size}`)

// ---------- per-case coverage ----------
function measure(fc: FightCase): { keys: string[]; error?: string } {
  post("Profiler.takePreciseCoverage") // reset counters
  const saved = [console.log, console.info, console.warn, console.debug, console.error]
  console.log = console.info = console.warn = console.debug = console.error = () => {}
  let trace: ReturnType<typeof runCase>
  try { trace = runCase(fc, undefined, false) } finally { [console.log, console.info, console.warn, console.debug, console.error] = saved }
  const res = post<{ result: import("./branch-cov").ScriptCov[] }>("Profiler.takePreciseCoverage")
  if (trace.error) return { keys: [], error: trace.error }
  const urls = openUrls()
  const counts: import("./branch-cov").Counts = new Map()
  bc.addCoverage(counts, res.result.filter(r => urls.has(r.url)))
  const keys: string[] = []
  for (const [k, a] of open) if ((bc.countOf(a, counts) ?? 0) > 0) keys.push(k)
  return { keys }
}

type Kept = { fc: FightCase; family: string; label: string; arms: string[] }
const kept: Kept[] = []
let tried = 0, errors = 0
function offer(fc: FightCase, family: string, label: string): boolean {
  tried++
  const { keys, error } = measure(fc)
  if (error) { errors++; return false }
  // only arms that are not visual/noncombat; drop arms whose only new hit is a pseudo arm of an otherwise-covered branch? keep all
  if (!keys.length) return false
  for (const k of keys) open.delete(k)
  kept.push({ fc: { ...fc, id: `branch-${family}-${String(kept.length).padStart(4, "0")}` }, family, label, arms: keys })
  return true
}

// ---------- corpus ----------
const corpus: FightCase[] = []
for (const f of ["cases.jsonl", "coverage-cases.jsonl"]) {
  for (const line of readFileSync(join(data, f), "utf8").split("\n")) if (line.trim()) corpus.push(JSON.parse(line))
}

// ---------- unit / item pools ----------
const allPkm = (Object.values(Pkm) as string[]).filter(n => n !== Pkm.DEFAULT)
const ownerOf = new Map<string, string>()
const profile = new Map<string, { skill: string; passive: string; range: number; types: string[]; hp: number }>()
for (const name of allPkm) {
  try {
    const p = PokemonFactory.createPokemonFromName(name)
    profile.set(name, { skill: p.skill, passive: p.passive, range: p.range, types: [...p.types], hp: p.hp })
    if (!ownerOf.has(p.skill) && p.passive !== Passive.INANIMATE) ownerOf.set(p.skill, name)
  } catch { /* placeholder */ }
}
const fighters = [...profile.entries()].filter(([, p]) => p.skill !== Ability.DEFAULT && p.passive !== Passive.INANIMATE && p.hp > 0).map(([n]) => n)
const abilities = (Object.values(Ability) as string[]).filter(a => a !== Ability.DEFAULT && a in AbilityStrategies)
const passives = Object.values(Passive) as string[]
const allItems = Object.values(Item) as string[]
const holdable = allItems.filter(i => !(UnholdableItems as string[]).includes(i))
const synergies = Object.values(Synergy) as string[]
const rules = Object.values(SpecialGameRule) as string[]

// ---------- mutations ----------
type Side = FightCase["blue"]
const sideOf = (fc: FightCase) => (random() < 0.7 ? fc.blue : fc.red)
const unitOf = (s: Side) => (s.units.length ? pick(s.units.filter(u => u.y > 0).length ? s.units.filter(u => u.y > 0) : s.units) : null)
const freeCell = (s: Side): [number, number] | null => {
  const used = new Set(s.units.map(u => u.x + "," + u.y))
  const cells: [number, number][] = []
  for (let y = 1; y <= 3; y++) for (let x = 0; x < 8; x++) if (!used.has(x + "," + y)) cells.push([x, y])
  return cells.length ? pick(cells) : null
}
let uid = 0
const mutations: ((fc: FightCase) => void)[] = [
  fc => { const u = unitOf(sideOf(fc)); if (u && u.items.length < 3) u.items.push(pick(holdable)) },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.items = [pick(holdable), pick(holdable), pick(holdable)].slice(0, int(1, 3)) },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.stars = int(1, 4) },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.skill = pick(abilities) },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.passive = pick(passives) },
  fc => { const u = unitOf(sideOf(fc)); if (u) { u.items = u.items.filter(i => i !== Item.REAPER_CLOTH).slice(0, 2); u.items.push(Item.REAPER_CLOTH) } },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.stats = { ...(u.stats ?? {}), maxPP: int(1, 40) } },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.name = pick(fighters) },
  fc => { const s = sideOf(fc); const c = freeCell(s); if (c) s.units.push({ id: "m" + uid++, name: pick(fighters), x: c[0], y: c[1], items: [] }) },
  fc => { const s = sideOf(fc); const c = freeCell(s); const u = unitOf(s); if (c && u) s.units.push({ ...clone(u), id: "m" + uid++, x: c[0], y: c[1] }) },
  fc => { const s = sideOf(fc); if (s.units.length > 1) s.units.splice(Math.floor(random() * s.units.length), 1) },
  fc => { const s = sideOf(fc); s.bonuses = [...(s.bonuses ?? []), [pick(synergies), int(1, 6)]] },
  fc => { const s = sideOf(fc); s.items = [...s.items, pick(allItems)] },
  fc => { const s = sideOf(fc); s.items = [...s.items, pick(WeatherRocks as string[])] },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.dishes = [pick(Dishes as string[])] },
  fc => { const u = unitOf(sideOf(fc)); if (u && u.items.length < 3) u.items.push(pick(Berries as string[])) },
  fc => { fc.rule = pick(rules) },
  fc => { fc.stage = int(1, 40) },
  fc => { fc.seed = Math.floor(random() * 2 ** 31) },
  fc => { const s = sideOf(fc) as any; s.playerState = { ...(s.playerState ?? {}), groundHoles: Array.from({ length: 32 }, () => int(0, 5)) } },
  fc => { const s = sideOf(fc) as any; s.playerState = { ...(s.playerState ?? {}), berryTreesStages: [int(0, 3), int(0, 3), int(0, 3)] } },
  fc => { const s = sideOf(fc) as any; s.playerState = { ...(s.playerState ?? {}), life: int(1, 100), money: int(0, 200), streak: int(-5, 5) } },
  fc => { const s = sideOf(fc); s.level = int(1, 9) },
  fc => { const u = unitOf(sideOf(fc)); if (u) u.types = [...new Set([...(u.types ?? profile.get(u.name)?.types ?? []), pick(synergies)])] }
]
function mutate(base: FightCase, n: number): FightCase {
  const fc = clone(base)
  for (let i = 0; i < n; i++) pick(mutations)(fc)
  return fc
}

// ---------- (1) targeted scenarios ----------
const started = performance.now()
const secs = () => (performance.now() - started) / 1000
for (const t of targetedCases()) {
  const ok = offer(t.fc, "t", t.label)
  if (args.verbose) console.error(`${ok ? "+" : " "} targeted ${t.label}`)
}
console.error(`targeted: kept ${kept.length}, open ${open.size}, ${secs().toFixed(0)}s`)

// ---------- (2) ability sweep ----------
const classFile = new Map<string, string>() // strategy class -> upstream file
for (const a of arms) { const cls = a.fn.split(".")[0]; if (a.file.startsWith("core/abilities/") && !classFile.has(cls)) classFile.set(cls, a.file) }
const hasOpen = (file: string) => [...open.values()].some(a => a.file === file)
const sweepRounds = Number(args["sweep-rounds"] ?? 24)
for (const ability of abilities) {
  const strategy = (AbilityStrategies as any)[ability]
  const file = classFile.get(strategy?.constructor?.name)
  if (!file || !hasOpen(file)) continue
  const owner = ownerOf.get(ability) ?? pick(fighters)
  for (let r = 0; r < sweepRounds && hasOpen(file); r++) {
    const fc = clone(pick(corpus))
    const s = r % 3 === 2 ? fc.red : fc.blue
    const unit = { id: "sw", name: owner, x: 3, y: 3, items: [] as string[], skill: ability, stars: (r % 4) + 1, stats: { maxPP: int(1, 30) } as Record<string, number> }
    if (r % 2 === 1) unit.items.push(Item.REAPER_CLOTH)
    const c = freeCell(s)
    if (c) { unit.x = c[0]; unit.y = c[1]; s.units.push(unit) } else { const u = s.units[0]; Object.assign(u, unit, { x: u.x, y: u.y }) }
    const m = r >= 8 ? mutate(fc, int(1, 3)) : fc
    offer(m, "sw", `${ability} r${r}`)
  }
}
console.error(`sweep: kept ${kept.length}, open ${open.size}, tried ${tried}, ${secs().toFixed(0)}s`)

// ---------- (3) coverage-guided mutation ----------
const fuzzSeconds = Number(args["fuzz-seconds"] ?? Infinity)
const fuzzIters = Number(args["fuzz-iters"] ?? 6000)
const fuzzStart = secs()
let it = 0
while (secs() - fuzzStart < fuzzSeconds && it < fuzzIters) {
  it++
  const base = kept.length && random() < 0.4 ? pick(kept).fc : pick(corpus)
  offer(mutate(base, int(1, 4)), "fz", "fuzz")
  if (it % 500 === 0) console.error(`fuzz ${it}: kept ${kept.length}, open ${open.size}, ${secs().toFixed(0)}s`)
}
console.error(`fuzz: ${it} iterations, kept ${kept.length}, open ${open.size}, tried ${tried}, errors ${errors}, ${secs().toFixed(0)}s`)

// ---------- write ----------
writeFileSync(join(data, "branch-cases.jsonl"), kept.map(k => JSON.stringify(k.fc)).join("\n") + "\n")
writeFileSync(join(data, "branch-selection.json"), JSON.stringify({
  generated: { seed: args.seed ?? 20261125, sweepRounds, fuzzSeconds, fuzzIterations: it, tried, errors },
  openAfter: [...open.keys()].sort(),
  cases: kept.map(k => ({ id: k.fc.id, family: k.family, label: k.label, arms: k.arms }))
}, null, 1))
console.error(`wrote ${kept.length} cases`)
