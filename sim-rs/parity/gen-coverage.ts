// Builds a supplementary parity corpus that exercises every combat feature the main corpus
// (data/cases.jsonl) misses or covers thinly, measured with runtime probes (coverage-probe.ts).
//
// Usage (from the lab root):
//   tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts [--baseline-every=1] [--rebaseline]
//   tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts sim-rs/parity/data/coverage-cases.jsonl sim-rs/parity/data/coverage.traces.jsonl
//   tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts --finalize --oracle-seconds=<s>
//
// Writes data/coverage-baseline.json (cached per-feature case counts of the main corpus),
// data/coverage-cases.jsonl, data/coverage-report.json and COVERAGE.md.
//
// Method: for every feature below its target count (5 cases for abilities, 3 otherwise), draw
// candidate fights from a feature-specific generator, run each through the probes and keep the
// first ones in which the feature actually fires. Everything is seeded, and the simulation is
// deterministic, so the output is reproducible.
import { createReadStream, existsSync, readFileSync, writeFileSync } from "node:fs"
import { createInterface } from "node:readline"
import { join } from "node:path"
import { probeCase, universe, holdableItems, nonCombatRegistry } from "./coverage-probe"
import type { FightCase } from "./oracle"
import PokemonFactory from "../../.upstream/app/models/pokemon-factory"
import { Pkm, PkmFamily } from "../../.upstream/app/types/enum/Pokemon"
import { Ability } from "../../.upstream/app/types/enum/Ability"
import { Passive } from "../../.upstream/app/types/enum/Passive"
import { Synergy } from "../../.upstream/app/types/enum/Synergy"
import { Item, TMs, AbilityPerTM, CraftableItemsNoScarves, ItemComponents, WeatherRocksByWeather, Dishes } from "../../.upstream/app/types/enum/Item"
import { Weather, PassivesAssociatedToWeather, WeatherAssociatedToSynergy } from "../../.upstream/app/types/enum/Weather"
import { SpecialGameRule } from "../../.upstream/app/types/enum/SpecialGameRule"
import { SynergyTiers, SynergyTiersThresholds } from "../../.upstream/app/config"
import { PVEStages } from "../../.upstream/app/models/pve-stages"
import { TownEncounters } from "../../.upstream/app/types/enum/TownEncounter"
import { FlowerMonByPot } from "../../.upstream/app/core/flower-pots"
import { seededRandom } from "../../engine"
import type { Side, Unit } from "../../types"

const here = __dirname
const data = join(here, "data")
const args = Object.fromEntries(process.argv.slice(2).map(a => a.replace(/^--/, "").split("=")).map(([k, v]) => [k, v ?? "1"]))
const random = seededRandom(Number(args.seed ?? 20261126))
const pick = <T>(xs: readonly T[]) => xs[Math.floor(random() * xs.length)]
const int = (lo: number, hi: number) => lo + Math.floor(random() * (hi - lo + 1))
const shuffle = <T>(xs: readonly T[]) => { const a = [...xs]; for (let i = a.length - 1; i > 0; i--) { const j = Math.floor(random() * (i + 1)); [a[i], a[j]] = [a[j], a[i]] } return a }

// ---------- unit profiles ----------
type Profile = { name: string; range: number; skill: string; passive: string; stars: number; types: string[]; family: string; hp: number; def: number }
const profiles = new Map<string, Profile>()
for (const name of Object.values(Pkm)) {
  if (name === Pkm.DEFAULT) continue
  try {
    const p = PokemonFactory.createPokemonFromName(name as Pkm)
    profiles.set(name, { name, range: p.range, skill: p.skill, passive: p.passive, stars: p.stars, types: [...p.types] as string[],
      family: PkmFamily[name as Pkm] ?? name, hp: p.hp, def: p.def })
  } catch { /* placeholder entries */ }
}
const all = [...profiles.values()]
const fighters = all.filter(p => p.skill !== Ability.DEFAULT && p.passive !== Passive.INANIMATE && p.hp > 0)
const sturdy = fighters.filter(p => p.stars >= 2 && p.hp >= 150 && p.range === 1)
const byType = (t: string) => fighters.filter(p => p.types.includes(t))

// Melee in front, ranged behind, filling rows 3 -> 1 (y=1 is the back row of the player's half).
const CELLS: [number, number][] = []
for (const y of [3, 2, 1]) for (const x of [3, 4, 2, 5, 1, 6, 0, 7]) CELLS.push([x, y])
type Spec = Partial<Unit> & { name: string }
function place(specs: Spec[], prefix = "c"): Unit[] {
  const order = specs.map((s, i) => ({ s, i, range: profiles.get(s.name)?.range ?? 1 })).sort((a, b) => a.range - b.range || a.i - b.i)
  return order.slice(0, CELLS.length).map((o, k) => ({ ...o.s, id: prefix + o.i, x: CELLS[k][0], y: CELLS[k][1], items: o.s.items ?? [] }) as Unit)
}
const side = (name: string, specs: Spec[], extra: Partial<Side> = {}): Side => ({ name, units: place(specs), items: [], level: Math.min(specs.length, 9), ...extra })
const randomSpecs = (n: number, itemChance = 0.4, pool = fighters): Spec[] =>
  Array.from({ length: n }, () => ({ name: pick(pool).name, items: random() < itemChance ? [pick(CraftableItemsNoScarves)] : [] }))
const distinctFamilies = (pool: Profile[], n: number) => {
  const seen = new Set<string>(); const out: Profile[] = []
  for (const p of shuffle(pool)) { if (seen.has(p.family)) continue; seen.add(p.family); out.push(p); if (out.length >= n) break }
  return out
}

// ---------- case assembly ----------
let serial = 0
const nextTick = () => (serial % 2 === 0 ? 16 : 25)
function mk(kind: string, blue: Side, red: Side, extra: Partial<FightCase> = {}): FightCase {
  const fc: FightCase = { id: `cov-${kind}-${String(serial).padStart(5, "0")}`, stage: extra.stage ?? int(10, 30), seed: Math.floor(random() * 2 ** 31), blue, red, tickMs: nextTick(), ...extra }
  serial++
  return fc
}
// Put the subject board on the red side half of the time, so both teams' code paths are hit.
const maybeSwap = (blue: Side, red: Side, swap: boolean) => swap ? { blue: { ...red, name: "blue" }, red: { ...blue, name: "red" } } : { blue, red }

// ---------- coverage bookkeeping ----------
const U = universe()
const universeAll = new Set(Object.values(U).flat())
const counts = new Map<string, number>()       // baseline + accepted
const baselineCounts = new Map<string, number>()
const added = new Map<string, number>()
const accepted: FightCase[] = []
const expected = new Map<string, { winner: string; ticks: number; weather: string }>()
const failures: Record<string, { attempts: number; errors: number; sample?: string }> = {}
let errorCount = 0, candidates = 0
const count = (f: string) => counts.get(f) ?? 0

function accept(fc: FightCase, features: Set<string>, trace: any) {
  accepted.push(fc)
  expected.set(fc.id, { winner: trace.winner, ticks: trace.ticks, weather: trace.weather })
  for (const f of features) { counts.set(f, count(f) + 1); added.set(f, (added.get(f) ?? 0) + 1) }
}
function run(fc: FightCase) {
  candidates++
  const r = probeCase(fc)
  if (r.trace.error) errorCount++
  return r
}
// Draw up to `attempts` candidates until `feature` has `need` cases.
function target(feature: string, need: number, attempts: number, gen: (k: number) => FightCase | null) {
  let errors = 0, tried = 0, sample: string | undefined
  for (let k = 0; k < attempts && count(feature) < need; k++) {
    const fc = gen(k)
    if (!fc) break
    tried++
    const r = run(fc)
    if (r.trace.error) { errors++; sample ??= r.trace.error.split("\n")[0].slice(0, 160); continue }
    if (r.features.has(feature)) accept(fc, r.features, r.trace)
  }
  if (count(feature) < need) failures[feature] = { attempts: tried, errors, ...(sample ? { sample } : {}) }
}

// ---------- baseline ----------
async function baseline() {
  const file = join(data, "coverage-baseline.json")
  const every = Number(args["baseline-every"] ?? 1)
  if (existsSync(file) && !args.rebaseline) {
    const b = JSON.parse(readFileSync(file, "utf8"))
    if (b.every === every) return b
  }
  const started = performance.now()
  const c: Record<string, number> = {}
  let n = 0, i = 0, errors = 0
  for await (const line of createInterface({ input: createReadStream(join(data, "cases.jsonl")) })) {
    if (!line.trim() || i++ % every) continue
    const r = probeCase(JSON.parse(line))
    if (r.trace.error) errors++
    r.features.forEach(f => { c[f] = (c[f] ?? 0) + 1 })
    n++
  }
  const b = { every, cases: n, errors, seconds: Math.round((performance.now() - started) / 100) / 10, counts: c }
  writeFileSync(file, JSON.stringify(b, null, 1))
  return b
}

// ---------- generators ----------
const abilityHolders = new Map<string, Profile[]>()
for (const p of all) abilityHolders.set(p.skill, [...(abilityHolders.get(p.skill) ?? []), p])
const passiveHolders = new Map<string, Profile[]>()
for (const p of all) if (p.passive) passiveHolders.set(p.passive, [...(passiveHolders.get(p.passive) ?? []), p])
const humans = byType(Synergy.HUMAN)
const tmByAbility = new Map(TMs.map(t => [AbilityPerTM[t] as string, t as string]))

function abilityCase(ability: string, k: number): FightCase {
  const holders = (abilityHolders.get(ability) ?? []).filter(p => p.hp > 0)
  const tm = tmByAbility.get(ability)
  let subject: Spec
  if (tm && (k % 2 === 0 || !holders.length)) subject = { name: pick(humans).name, items: [tm, ...(random() < 0.5 ? [pick(CraftableItemsNoScarves)] : [])] }
  else if (holders.length && k < 20) subject = { name: pick(holders).name, items: random() < 0.5 ? [pick(CraftableItemsNoScarves)] : [] }
  else subject = { name: pick(k % 3 ? fighters : sturdy).name, skill: ability, items: random() < 0.5 ? [pick(CraftableItemsNoScarves)] : [] }
  const n = int(3, 5)
  const blue = side("blue", [subject, ...randomSpecs(n)])
  const red = side("red", randomSpecs(n + int(0, 1)))
  return mk("ability", ...Object.values(maybeSwap(blue, red, k % 3 === 2)) as [Side, Side])
}

// Units whose ability removes or steals held items mid-fight (reaches OnItemRemovedEffect).
const itemThieves = fighters.filter(p => ([Ability.KNOCK_OFF, Ability.THIEF, Ability.TRICK_OR_TREAT, Ability.PICKUP] as string[]).includes(p.skill))
function itemCase(item: string, k: number, ownerPool = sturdy, removal = false): FightCase {
  const carrier = pick(k % 4 === 3 ? fighters : ownerPool)
  const n = int(4, 6)
  const extra = removal && k % 3 === 2 ? [Item.MAX_REVIVE] : random() < 0.3 ? [pick(CraftableItemsNoScarves)] : []
  const blue = side("blue", [{ name: carrier.name, items: [item, ...extra.filter(e => e !== item)] }, ...randomSpecs(n - 1)])
  const redSpecs = randomSpecs(n, 0.6)
  if (removal) for (let i = 0; i < 2; i++) redSpecs[i] = { name: pick(itemThieves).name, items: [] }
  const red = side("red", redSpecs)
  return mk("item", ...Object.values(maybeSwap(blue, red, k % 2 === 1)) as [Side, Side], k % 10 === 9 ? { ghost: true } : {})
}

function playerItemCase(item: string, k: number): FightCase {
  const weather = [...WeatherRocksByWeather.entries()].find(([, rock]) => rock === item)?.[0]
  const syn = weather ? [...WeatherAssociatedToSynergy.entries()].find(([, w]) => w === weather)?.[0] : undefined
  const pool = syn ? byType(syn) : item === Item.CELL_BATTERY ? byType(Synergy.ELECTRIC) : byType(Synergy.FAIRY)
  const n = int(4, 6)
  const specs = [...distinctFamilies(pool, k % 2 ? 3 : int(2, 4)).map(p => ({ name: p.name, items: [] as string[] })), ...randomSpecs(n - 3)]
  const copies = weather ? int(1, 3) : 1
  const blue = side("blue", specs, { items: Array(copies).fill(item) })
  const red = side("red", randomSpecs(n, 0.5))
  return mk("playeritem", ...Object.values(maybeSwap(blue, red, k % 2 === 1)) as [Side, Side])
}

const tierInfo: { syn: string; tier: number; effect: string; threshold: number }[] = []
for (const [syn, effects] of Object.entries(SynergyTiers)) (effects as string[]).forEach((effect, tier) =>
  tierInfo.push({ syn, tier, effect, threshold: SynergyTiersThresholds[syn as Synergy][tier] }))
function tierCase(info: (typeof tierInfo)[number], team: "blue" | "red", k: number): FightCase {
  const pool = byType(info.syn)
  const wanted = Math.min(info.threshold, k % 2 ? 6 : 8)
  const units = distinctFamilies(pool, wanted)
  const bonus = info.threshold - units.length
  const specs: Spec[] = units.map(p => ({ name: p.name, items: random() < 0.3 ? [pick(CraftableItemsNoScarves)] : [] }))
  if (specs.length < 4) specs.push(...randomSpecs(4 - specs.length))
  const subject = side("s", specs, bonus > 0 ? { bonuses: [[info.syn, bonus]] } : {})
  const other = side("o", randomSpecs(int(5, 7), 0.5))
  const blue = team === "blue" ? subject : other, red = team === "blue" ? other : subject
  return mk("tier", { ...blue, name: "blue" }, { ...red, name: "red" }, { stage: int(15, 30) })
}

const weatherPassive = new Map<string, string>()
for (const [w, ps] of PassivesAssociatedToWeather) weatherPassive.set(w, ps[0])
function weatherCase(weather: string, k: number): FightCase {
  const rock = WeatherRocksByWeather.get(weather as Weather)
  const syn = [...WeatherAssociatedToSynergy.entries()].find(([, w]) => w === weather)?.[0]
  const n = int(4, 6)
  const specs: Spec[] = syn ? distinctFamilies(byType(syn), 3).map(p => ({ name: p.name, items: [] })) : []
  specs.push(...randomSpecs(n - specs.length))
  const mode = k % 3
  const extra: Partial<Side> = {}
  if (mode === 0 && rock) extra.items = [rock, rock, rock]
  else if (weatherPassive.has(weather)) specs[0] = { ...specs[0], passive: weatherPassive.get(weather) }
  else if (rock) extra.items = [rock, rock, rock]
  const blue = side("blue", specs, extra)
  const red = side("red", randomSpecs(n, 0.5))
  return mk("weather", ...Object.values(maybeSwap(blue, red, k % 2 === 1)) as [Side, Side])
}

function ruleCase(rule: string, k: number): FightCase {
  const n = int(4, 7)
  const blue = side("blue", randomSpecs(n, 0.5)), red = side("red", randomSpecs(n, 0.5))
  return mk("rule", blue, red, { rule, ...(k % 4 === 3 ? { ghost: true } : {}) })
}

const pveSide = (stage: number, marowak: boolean): Side => {
  const board = PokemonFactory.makePveBoard(PVEStages[stage], false, marowak)
  const units: Unit[] = []
  let i = 0
  board.forEach((p: any) => units.push({
    id: "pve" + i++, name: p.name, x: p.positionX, y: p.positionY, stars: p.stars, items: [...p.items], types: [...p.types],
    skill: p.skill, passive: p.passive,
    stats: { hp: p.hp, maxHP: p.maxHP, atk: p.atk, def: p.def, speDef: p.speDef, speed: p.speed, range: p.range, maxPP: p.maxPP, ap: p.ap, luck: p.luck, critChance: p.critChance, critPower: p.critPower, shield: p.shield }
  }))
  return { name: "pve", units, items: [] }
}
function pveCase(stage: number, k: number): FightCase {
  const n = Math.min(9, Math.max(2, Math.round(stage / 3)))
  const blue = side("blue", randomSpecs(n, stage > 10 ? 0.6 : 0.2))
  return mk("pve", blue, pveSide(stage, k % 2 === 1 && !!PVEStages[stage].marowakItems), { stage, pve: true })
}

function passiveCase(passive: string, k: number, revive = k % 3 === 1, strong = false): FightCase {
  const holders = (passiveHolders.get(passive) ?? []).filter(p => p.hp > 0)
  const subject: Spec = holders.length && k < 18
    ? { name: pick(holders).name, items: revive ? [Item.MAX_REVIVE] : random() < 0.4 ? [pick(CraftableItemsNoScarves)] : [] }
    : { name: pick(sturdy).name, passive, items: revive ? [Item.MAX_REVIVE] : [] }
  const n = int(3, 5)
  const blue = side("blue", [subject, ...randomSpecs(n)])
  // Heavy hitters with full builds, for effects that need a one-shot KO (resurrection hooks).
  const red = side("red", strong ? Array.from({ length: n + 2 }, () => ({ name: pick(fighters.filter(p => p.stars >= 3)).name, items: shuffle(CraftableItemsNoScarves).slice(0, 3) }))
    : randomSpecs(n + 1, 0.5))
  return mk("passive", ...Object.values(maybeSwap(blue, red, k % 2 === 1)) as [Side, Side], k % 8 === 7 ? { ghost: true } : {})
}

function dishCase(dish: string, k: number): FightCase {
  const gourmet = byType(Synergy.GOURMET)
  const n = int(4, 6)
  const specs = randomSpecs(n)
  specs[0] = { name: pick(k % 2 ? sturdy : fighters).name, dishes: [dish], items: [] }
  if (k % 3 === 2 && gourmet.length) specs[1] = { name: pick(gourmet).name, dishes: [dish], items: [] }
  const blue = side("blue", specs), red = side("red", randomSpecs(n, 0.5))
  return mk("dish", ...Object.values(maybeSwap(blue, red, k % 2 === 1)) as [Side, Side])
}

// playerState mechanics
const groundTier = (tier: number, k: number) => {
  const info = tierInfo.find(t => t.syn === Synergy.GROUND && t.tier === tier)!
  const fc = tierCase(info, k % 2 ? "red" : "blue", k)
  return fc
}
function playerStateCase(feature: string, k: number): FightCase | null {
  const subjectTeam: "blue" | "red" = k % 2 ? "red" : "blue"
  const withState = (fc: FightCase, ps: Record<string, unknown>) => { (fc[subjectTeam] as any).playerState = ps; fc.id = fc.id.replace("cov-tier", "cov-pstate"); return fc }
  const holes = (f: () => number) => Array.from({ length: 24 }, f)
  switch (feature) {
    case "playerState:groundHoles": {
      const fc = groundTier(k % 4, k)
      const team = fc.blue.bonuses || fc.blue.units.some(u => profiles.get(u.name)?.types.includes(Synergy.GROUND)) ? "blue" : "red"
      ;(fc[team] as any).playerState = { groundHoles: holes(() => int(0, 5)) }
      fc.id = fc.id.replace("cov-tier", "cov-pstate")
      return fc
    }
    case "playerState:groundHolesFullRows": {
      const fc = groundTier(3, 0)
      const team = fc.blue.units.filter(u => profiles.get(u.name)?.types.includes(Synergy.GROUND)).length >= 3 ? "blue" : "red"
      ;(fc[team] as any).playerState = { groundHoles: holes(() => 5) }
      fc.id = fc.id.replace("cov-tier", "cov-pstate")
      return fc
    }
    case "playerState:zygardeCells": {
      const zy = passiveHolders.get(Passive.ZYGARDE) ?? []
      if (!zy.length) return null
      const blue = side("blue", [{ name: pick(zy).name, items: [] }, ...randomSpecs(int(3, 5))])
      const red = side("red", randomSpecs(5, 0.5))
      return withState(mk("pstate", ...Object.values(maybeSwap(blue, red, subjectTeam === "red")) as [Side, Side]), { groundHoles: holes(() => (random() < 0.4 ? 5 : int(0, 4))) })
    }
    case "playerState:flowerPotSpawn": {
      const info = tierInfo.find(t => t.syn === Synergy.FLORA && t.tier === k % 4)!
      const fc = tierCase(info, subjectTeam, k)
      const pots = Object.values(FlowerMonByPot).map(line => {
        const name = line[Math.min(line.length - 1, int(0, 2))]
        const p = PokemonFactory.createPokemonFromName(name)
        return { name, stars: p.stars, hp: p.hp + int(0, 60), maxHP: p.maxHP + int(0, 60), atk: p.atk, def: p.def, speDef: p.speDef, ap: p.ap, items: random() < 0.3 ? [pick(ItemComponents)] : [] }
      })
      ;(fc[subjectTeam] as any).playerState = { flowerPots: pots }
      fc.id = fc.id.replace("cov-tier", "cov-pstate")
      return fc
    }
    case "playerState:moneyGholdengo": {
      const holders = passiveHolders.get(Passive.GHOLDENGO) ?? []
      if (!holders.length) return null
      const blue = side("blue", [{ name: pick(holders).name, items: [] }, ...randomSpecs(int(3, 5))])
      const red = side("red", randomSpecs(5, 0.5))
      return withState(mk("pstate", ...Object.values(maybeSwap(blue, red, subjectTeam === "red")) as [Side, Side]), { money: int(50, 120), maxInterest: 5 })
    }
    case "playerState:lifeTimeTravel": {
      const holders = abilityHolders.get(Ability.TIME_TRAVEL) ?? []
      if (!holders.length) return null
      const blue = side("blue", [{ name: pick(holders).name, items: [] }, ...randomSpecs(int(3, 4))])
      const red = side("red", randomSpecs(5, 0.5))
      return withState(mk("pstate", ...Object.values(maybeSwap(blue, red, subjectTeam === "red")) as [Side, Side]), { life: int(10, 90) })
    }
    case "playerState:moneyPickup": {
      const holders = abilityHolders.get(Ability.PICKUP) ?? []
      if (!holders.length) return null
      const blue = side("blue", [{ name: pick(holders).name, items: [] }, ...randomSpecs(int(3, 4))])
      const red = side("red", randomSpecs(5, 0.5))
      const fc = mk("pstate", blue, red)
      ;(fc.blue as any).playerState = { money: int(5, 40) }
      ;(fc.red as any).playerState = { money: int(5, 40) }
      return fc
    }
  }
  if (feature.startsWith("playerState:atlas:")) {
    const node = feature.slice("playerState:atlas:".length)
    const looplet = node.startsWith("looplet_")
    const specs = randomSpecs(int(4, 6), 0.4)
    if (looplet) specs[0].items = ["LOOPLET"]
    const blue = side("blue", specs)
    const red = side("red", randomSpecs(5, 0.5))
    // Ampharos counts unlocked encounter nodes; add a few so its shield is not trivially 10.
    const extra = node === "ampharos" ? ["croagunk", "wobbuffet", "lapras"].slice(0, 1 + (k % 3)) : []
    return withState(mk("pstate", ...Object.values(maybeSwap(blue, red, subjectTeam === "red")) as [Side, Side]),
      { atlasUnlockedNodes: ["root", ...extra, node] })
  }
  return null
}

// Generic fallback: real-looking boards with items, both sides itemized.
function genericCase(k: number): FightCase {
  const n = int(4, 8)
  const specs = (m: number) => Array.from({ length: m }, () => ({ name: pick(fighters).name, items: shuffle(CraftableItemsNoScarves).slice(0, int(0, 3)) }))
  const blue = side("blue", specs(n)), red = side("red", specs(n + int(-1, 1)))
  return mk("generic", blue, red, { stage: int(10, 35), ...(k % 6 === 5 ? { ghost: true } : {}) })
}

// 3-item builds: every craftable item in at least three full builds, all units carrying three.
function comboCases(rounds: number): FightCase[] {
  const out: FightCase[] = []
  const pool = CraftableItemsNoScarves as string[]
  for (let r = 0; r < rounds; r++) {
    const order = shuffle(pool)
    const triples: string[][] = []
    for (let i = 0; i < order.length; i += 3) {
      const t = order.slice(i, i + 3)
      while (t.length < 3) t.push(pick(pool.filter(x => !t.includes(x))))
      triples.push(t)
    }
    for (let i = 0; i < triples.length; i += 5) {
      const team = triples.slice(i, i + 5)
      const blue = side("blue", team.map(items => ({ name: pick(fighters).name, items })))
      const red = side("red", Array.from({ length: Math.max(team.length, 4) }, () => ({ name: pick(fighters).name, items: shuffle(pool).slice(0, 3) })))
      out.push(mk("combo", blue, red, { stage: int(20, 35) }))
    }
  }
  return out
}

// ---------- main ----------
async function generate() {
  const started = performance.now()
  const base = await baseline()
  for (const [f, c] of Object.entries(base.counts as Record<string, number>)) { baselineCounts.set(f, c); counts.set(f, c) }
  console.error(`baseline: ${base.cases} cases (every ${base.every}), ${base.seconds}s`)
  const need = (cat: string) => (cat === "ability" ? 5 : 3)
  const gaps = (cat: string) => U[cat].filter(f => count(f) < need(cat))
  const progress = (label: string) => console.error(`${label}: ${accepted.length} cases, ${candidates} candidates, ${((performance.now() - started) / 1000).toFixed(0)}s`)

  for (const f of gaps("ability")) target(f, 5, 40, k => abilityCase(f.slice(8), k))
  progress("abilities")
  // Red-team casts: same generator with the subject on the red side.
  for (const f of gaps("abilityRed")) target(f, 3, 24, k => abilityCase(f.slice(11), 3 * k + 2))
  progress("abilities (red)")
  for (const f of gaps("tm")) target(f, 3, 30, k => abilityCase(f.slice(3), 2 * k))
  progress("tms")
  for (const f of gaps("item")) target(f, 3, 30, k => itemCase(f.slice(5), k))
  for (const f of gaps("itemEffect")) target(f, 3, 40, k => itemCase(f.slice(11), k, k % 2 ? sturdy : fighters))
  for (const f of gaps("itemEffectPart")) target(f, 3, 200, k => itemCase(f.slice(15).split("#")[0], k, k % 2 ? sturdy : fighters, k >= 10))
  progress("items")
  for (const f of gaps("playerItem")) target(f, 3, 20, k => playerItemCase(f.slice(11), k))
  progress("player items")
  for (const team of ["blue", "red"] as const) for (const info of tierInfo) {
    const f = `tier:${team}:${info.effect}`
    if (count(f) < 3) target(f, 3, 16, k => tierCase(info, team, k))
  }
  progress("synergy tiers")
  for (const f of gaps("weather")) target(f, 3, 24, k => weatherCase(f.slice(8), k))
  for (const f of gaps("rule")) target(f, 3, 6, k => ruleCase(f.slice(5), k))
  for (const stage of Object.keys(PVEStages).map(Number)) {
    const f = "pve:" + PVEStages[stage].name
    // Several stages share a name; give each stage number its own three fights.
    const before = accepted.filter(c => c.pve && c.stage === stage).length
    for (let k = 0; k < 12 && accepted.filter(c => c.pve && c.stage === stage).length - before < 3; k++) {
      const fc = pveCase(stage, k); const r = run(fc)
      if (!r.trace.error && r.features.has(f)) accept(fc, r.features, r.trace)
    }
  }
  for (let k = 0; count("mode:ghost") < (baselineCounts.get("mode:ghost") ?? 0) + 20 && k < 40; k++) {
    const fc = genericCase(5 + 6 * k); fc.ghost = true; const r = run(fc)
    if (!r.trace.error) accept(fc, r.features, r.trace)
  }
  progress("weather/rules/pve/ghost")
  for (const f of gaps("passive")) target(f, 3, 30, k => passiveCase(f.slice(8), k))
  for (const f of gaps("passiveEffect")) target(f, 3, 30, k => passiveCase(f.slice(14), k))
  for (const f of gaps("passiveEffectPart")) target(f, 3, 200, k => passiveCase(f.slice(18).split("#")[0], k % 18, k % 2 === 0 || k % 3 === 1, k >= 20))
  progress("passives")
  for (const f of gaps("dish")) target(f, 3, 12, k => dishCase(f.slice(5), k))
  for (const f of gaps("dishEffect")) target(f, 3, 20, k => dishCase(f.slice(11), k))
  for (const f of gaps("dishEffectPart")) target(f, 3, 20, k => dishCase(f.slice(15).split("#")[0], k))
  progress("dishes")
  for (const f of gaps("playerState")) target(f, 3, 30, k => playerStateCase(f, k))
  progress("player state")
  // Remaining gaps (status triggers, effect classes, applyEffect branches...): generic boards,
  // keep any candidate that adds a case to an under-covered feature.
  const thin = () => new Set([...universeAll].filter(f => count(f) < (f.startsWith("ability:") ? 5 : 3)))
  let pending = thin()
  for (let k = 0; k < Number(args.generic ?? 1500) && pending.size; k++) {
    const fc = genericCase(k); const r = run(fc)
    if (r.trace.error) continue
    if ([...r.features].some(f => pending.has(f))) { accept(fc, r.features, r.trace); pending = thin() }
  }
  progress("generic fill")
  for (const fc of comboCases(Number(args["combo-rounds"] ?? 20))) {
    const r = run(fc)
    if (!r.trace.error) accept(fc, r.features, r.trace)
  }
  progress("item combos")
  // Retry still-thin features once more with their own generator (after counts moved).
  for (const f of thin()) failures[f] ??= { attempts: 0, errors: 0 }
  for (const f of Object.keys(failures)) if (count(f) >= (f.startsWith("ability:") ? 5 : 3)) delete failures[f]

  writeFileSync(join(data, "coverage-cases.jsonl"), accepted.map(c => JSON.stringify(c)).join("\n") + "\n")
  writeFileSync(join(data, "coverage-expected.json"), JSON.stringify(Object.fromEntries(expected)))
  const seconds = (performance.now() - started) / 1000
  writeReport({ base, seconds })
  console.error(`wrote ${accepted.length} cases from ${candidates} candidates (${errorCount} candidate errors) in ${seconds.toFixed(0)}s`)
}

// ---------- report ----------
function holes(cat: string) {
  return U[cat].filter(f => count(f) === 0)
}
const reasons: Record<string, string> = {}
function explain(f: string): string {
  if (reasons[f]) return reasons[f]
  const name = f.split(":").slice(1).join(":")
  const fail = failures[f]
  if (f.startsWith("ability:")) {
    if (!abilityHolders.has(name) && !tmByAbility.has(name)) return `no unit has it; skill override attempted ${fail?.attempts ?? 0}x${fail?.sample ? " (error: " + fail.sample + ")" : ""}`
  }
  if (f === "item:WONDER_BOX") return "replaced by two random craftable items when the fight starts (applyItemsEffects), so it is never held during a fight; the swap itself runs in every WONDER_BOX case"
  if (f.startsWith("passive:") && !passiveHolders.has(name)) return "no unit carries it; passive override attempted"
  if (fail?.sample) return `${fail.attempts} candidates, ${fail.errors} errored: ${fail.sample}`
  if (fail) return `${fail.attempts} targeted candidates did not trigger it`
  return "not targeted"
}
function writeReport({ base, seconds, oracle }: { base: any; seconds?: number; oracle?: any }) {
  const cats = Object.keys(U)
  const need = (f: string) => (f.startsWith("ability:") ? 5 : 3)
  const perCategory = Object.fromEntries(cats.map(cat => {
    const fs = U[cat]
    const b = fs.filter(f => (baselineCounts.get(f) ?? 0) > 0).length
    const a = fs.filter(f => count(f) > 0).length
    const bThin = fs.filter(f => (baselineCounts.get(f) ?? 0) >= need(f)).length
    const aThin = fs.filter(f => count(f) >= need(f)).length
    return [cat, { features: fs.length, coveredBefore: b, coveredAfter: a, atTargetBefore: bThin, atTargetAfter: aThin }]
  }))
  const uncovered = Object.fromEntries(cats.map(cat => [cat, holes(cat).map(f => ({ feature: f, reason: explain(f) }))]).filter(([, v]) => (v as any[]).length))
  const thin = Object.fromEntries(cats.map(cat => [cat, U[cat].filter(f => count(f) > 0 && count(f) < need(f)).map(f => `${f} (${count(f)})`)]).filter(([, v]) => (v as any[]).length))
  const kinds: Record<string, number> = {}
  for (const c of accepted) { const k = c.id.split("-")[1]; kinds[k] = (kinds[k] ?? 0) + 1 }
  const report = {
    generated: { cases: accepted.length, candidates, candidateErrors: errorCount, seconds: seconds && Math.round(seconds), kinds,
      tick16: accepted.filter(c => c.tickMs === 16).length, ghost: accepted.filter(c => c.ghost).length, pve: accepted.filter(c => c.pve).length },
    baseline: { cases: base.cases, sampledEvery: base.every, errors: base.errors, seconds: base.seconds },
    targets: { ability: 5, other: 3 },
    perCategory, uncovered, belowTarget: thin,
    nonCombatExcluded: nonCombatRegistry(),
    oracle,
    featureCounts: Object.fromEntries([...universeAll].sort().map(f => [f, [baselineCounts.get(f) ?? 0, added.get(f) ?? 0]]))
  }
  writeFileSync(join(data, "coverage-report.json"), JSON.stringify(report, null, 1))
  const rows = cats.map(cat => { const p = perCategory[cat] as any; return `| ${cat} | ${p.features} | ${p.coveredBefore} | ${p.coveredAfter} | ${p.atTargetBefore} | ${p.atTargetAfter} |` })
  const md = [
    "# Parity corpus coverage",
    "",
    "`gen-coverage.ts` measures which upstream combat features fire in `data/cases.jsonl` (runtime probes in",
    "`coverage-probe.ts`; upstream is not modified) and writes `data/coverage-cases.jsonl`, a supplementary corpus",
    "of fights selected because a probe showed the targeted feature firing in them. Target: 5 cases per ability, 3 per other feature.",
    "",
    `Baseline: ${base.cases} cases of cases.jsonl${base.every > 1 ? ` (every ${base.every}th)` : ""}. Supplement: ${accepted.length} cases`
      + ` (${Object.entries(kinds).map(([k, v]) => `${k} ${v}`).join(", ")}), chosen from ${candidates} candidates.`,
    oracle ? `Oracle: ${oracle.traced} traces in ${oracle.seconds}s, ${oracle.errors} errors, ${oracle.mismatches} outcome mismatches vs the probe run.` : "",
    "",
    "| category | features | covered before | covered after | at target before | at target after |",
    "|---|---|---|---|---|---|",
    ...rows,
    "",
    "Feature keys: `ability` cast; `tm` TM ability cast by a Human holding the TM; `item` held by a unit alive at 3 s;",
    "`itemEffect`/`passiveEffect`/`dishEffect` an effect from that registry applied; `playerItem` in `side.items` during a fight >= 3 s;",
    "`tier` synergy tier active for that team; `applyEffect` Simulation.applyEffect branch; `effectClass`/`effectInstance` effect apply();",
    "`status` Status.trigger* call; `passive` on a unit alive at 3 s; `dish` consumed at fight start.",
    "",
    "## Uncovered",
    "",
    ...Object.entries(uncovered).flatMap(([cat, list]) => [`**${cat}** (${(list as any[]).length})`, "", ...(list as any[]).map(u => `- \`${u.feature}\`: ${u.reason}`), ""]),
    "## Below target",
    "",
    ...(Object.keys(thin).length ? Object.entries(thin).map(([cat, list]) => `- **${cat}**: ${(list as string[]).join(", ")}`) : ["(none)"]),
    "",
    "## Reproduce",
    "",
    "```",
    "tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts            # add --rebaseline after cases.jsonl changes",
    "tsx --tsconfig tsconfig.full.json sim-rs/parity/oracle.ts sim-rs/parity/data/coverage-cases.jsonl sim-rs/parity/data/coverage.traces.jsonl",
    "tsx --tsconfig tsconfig.full.json sim-rs/parity/gen-coverage.ts --finalize --oracle-seconds=<s>",
    "```",
    "",
    "Registry entries whose effects only run outside fights (shop/pick phase) are excluded from the universe; see `nonCombatExcluded` in `data/coverage-report.json`.",
    ""
  ].join("\n")
  writeFileSync(join(here, "COVERAGE.md"), md)
}

async function finalize() {
  // Verify the oracle traces: no errors, and outcomes identical to the probe run.
  const expectedOutcomes = JSON.parse(readFileSync(join(data, "coverage-expected.json"), "utf8"))
  let traced = 0, errors = 0, mismatches = 0
  const errorIds: string[] = [], mismatchIds: string[] = []
  for await (const line of createInterface({ input: createReadStream(join(data, "coverage.traces.jsonl")) })) {
    if (!line) continue
    const head = line.slice(0, 400)
    const id = /"id":"([^"]+)"/.exec(head)?.[1] ?? "?"
    const tail = line.slice(-200000)
    traced++
    const winner = /"winner":"(\w+)"/.exec(head)?.[1], ticks = Number(/"ticks":(\d+)/.exec(head)?.[1])
    if (/"error":"/.test(tail.slice(-20000))) { errors++; errorIds.push(id) }
    const e = expectedOutcomes[id]
    if (!e || e.winner !== winner || e.ticks !== ticks) { mismatches++; mismatchIds.push(id) }
  }
  const report = JSON.parse(readFileSync(join(data, "coverage-report.json"), "utf8"))
  // Rebuild bookkeeping from the saved report so the markdown can be rewritten.
  for (const [f, [b, a]] of Object.entries(report.featureCounts as Record<string, [number, number]>)) {
    baselineCounts.set(f, b); counts.set(f, b + a); if (a) added.set(f, a)
  }
  for (const line of readFileSync(join(data, "coverage-cases.jsonl"), "utf8").split("\n")) if (line) accepted.push(JSON.parse(line))
  candidates = report.generated.candidates; errorCount = report.generated.candidateErrors
  for (const list of Object.values(report.uncovered ?? {}) as any[]) for (const u of list) reasons[u.feature] = u.reason
  const base = { cases: report.baseline.cases, every: report.baseline.sampledEvery, errors: report.baseline.errors, seconds: report.baseline.seconds }
  writeReport({ base, seconds: report.generated.seconds, oracle: { traced, seconds: Number(args["oracle-seconds"] ?? 0), errors, errorIds, mismatches, mismatchIds: mismatchIds.slice(0, 50) } })
  console.error(`finalized: ${traced} traces, ${errors} errors, ${mismatches} mismatches`)
}

if (args.finalize) finalize()
else generate()
