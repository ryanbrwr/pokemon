// Branch coverage of the pinned upstream combat code from raw V8 block coverage.
//
// 1. Run anything (normally parity/oracle.ts) with NODE_V8_COVERAGE=<dir>. Node then writes V8
//    precise block coverage (exact execution counts per block) plus the tsx/esbuild source maps.
// 2. This script enumerates every branch arm of the upstream sources with oxc-parser (if/else incl.
//    implicit else, ?:, && || ?? right side and short-circuit, switch cases, catch, loop bodies,
//    function bodies), maps each arm's first token through the source map into the transformed
//    script and reads its V8 count (innermost range wins; counts of several dirs are summed).
//
// Usage:
//   tsx sim-rs/parity/branch/branch-cov.ts --cov=<dir>[,<dir>...] --out=<report.json> [--txt=<report.txt>]
//
// Scope (combat-reachable code, see REPORT.md): .upstream/app/core/** minus lobby/meta files,
// models/colyseus-models/{status,pokemon,player,synergies}.ts and the combat utils.
// Arms whose statements are all broadcasts/logging are tagged "visual"; arms of pokemon.ts and
// player.ts functions that only run outside fights are tagged "noncombat". Both stay in the JSON
// but are excluded from the combat totals.
import { readFileSync, readdirSync, writeFileSync, statSync } from "node:fs"
import { join, relative } from "node:path"
import { createRequire } from "node:module"

const lab = join(__dirname, "..", "..", "..")
const upstream = join(lab, ".upstream", "app")
const req = createRequire(join(lab, ".upstream", "package.json"))
const oxc = req("oxc-parser")
const tm = createRequire(join(lab, ".full-upstream", "package.json"))("@jridgewell/trace-mapping")

const args = Object.fromEntries(process.argv.slice(2).map(a => { const [k, ...v] = a.replace(/^--/, "").split("="); return [k, v.join("=")] }))
const covDirs: string[] = (args.cov ?? "").split(",").filter(Boolean)
export const UPSTREAM = upstream

// ---------- scope ----------
const NON_COMBAT_CORE = new Set([
  "bot.ts", "bot-logic.ts", "collection.ts", "credits.ts", "design.ts", "eggs.ts", "elo.ts", "expeditions.ts",
  "matchmaking.ts", "mini-game.ts", "pending-game-manager.ts", "scribbles.ts", "tileset.ts", "tournament-logic.ts",
  "trade-logic.ts", "terrain.ts", "dps.ts", "elo-engine.ts", "masker.ts", "bot-manager.ts"
])
const COMBAT_UTILS = ["array.ts", "board.ts", "distance.ts", "map.ts", "number.ts", "object.ts", "orientation.ts", "pathfind.ts", "random.ts", "weather.ts"]
function walkTs(dir: string): string[] {
  return readdirSync(dir).flatMap(n => {
    const p = join(dir, n)
    if (statSync(p).isDirectory()) return n === "evolution-logic" ? [] : walkTs(p)
    return n.endsWith(".ts") && !n.endsWith(".d.ts") && !n.endsWith(".test.ts") ? [p] : []
  })
}
export function scopeFiles(): string[] {
  const core = walkTs(join(upstream, "core")).filter(p => !(relative(join(upstream, "core"), p).indexOf("/") < 0 && NON_COMBAT_CORE.has(relative(join(upstream, "core"), p))))
  const models = ["status", "pokemon", "player", "synergies"].map(n => join(upstream, "models", "colyseus-models", n + ".ts"))
  const utils = COMBAT_UTILS.map(n => join(upstream, "utils", n))
  return [...core, ...models, ...utils]
}
// pokemon.ts / player.ts: functions that run inside a fight (or in the fight setup the harness runs).
const POKEMON_COMBAT_FNS = /^(beforeSimulationStart|afterSimulationStart|onSpawn|onItemRemoved|onItemGiven|applyStat|addAttack|addDefense|addSpecialDefense|addSpeed|addShield|addPP|addMaxHP|addAbilityPower|addCritChance|addCritPower|addLuck|addDodgeChance|get [a-zA-Z]+|constructor|postConstructor)$/
const PLAYER_NONCOMBAT_FNS = /^(getCurrentBattle|addBattleResult|getLastBattle|getLastBattleResult|getLastPlayerBattle|resetStreak|addExperience|onLevelUp|updateRegionalPool|getRegionalPokemons|updateFishingRods|transformPokemon|getFirstAvailablePositionInBench|getFreeBenchSlots|updateArtificialItems|updateWeatherRocks|updateTms|updateFishingRod|getPokemonAt|sellPokemon|onSell|clearHand|refreshShop|pickPokemon|toDto|onStageStart|chargeCellBattery|giveRandomItems)$/

// ---------- coverage ----------
type Range = { startOffset: number; endOffset: number; count: number }
export type ScriptCov = { url: string; functions: { ranges: Range[] }[] }
type SourceMapInfo = { lineLengths: number[]; data: any }
type Script = { len: number; lineStarts: number[]; map: any; mappings: [number, number][] | null }
const scripts = new Map<string, Script>() // url -> transformed-script geometry + source map
export type Counts = Map<string, Int32Array> // url -> per-offset execution count
function lineStartsOf(lengths: number[]) { const s: number[] = []; let o = 0; for (const l of lengths) { s.push(o); o += l + 1 } return s }
export function registerScript(url: string, sm: SourceMapInfo) {
  // the last line is tsx's inline source-map comment, whose size differs with/without NODE_V8_COVERAGE
  const code = sm.lineLengths.slice(0, -1)
  const len = code.reduce((a: number, b: number) => a + b + 1, 0)
  const old = scripts.get(url)
  if (old) { if (old.len !== len) throw new Error("transformed source differs between runs: " + url); return }
  scripts.set(url, { len, lineStarts: lineStartsOf(code), map: new tm.TraceMap(sm.data), mappings: null })
}
// add one V8 coverage result (list of scripts) into `into`
export function addCoverage(into: Counts, result: ScriptCov[]) {
  for (const r of result) {
    const s = scripts.get(r.url)
    if (!s) continue
    let acc = into.get(r.url)
    if (!acc) { acc = new Int32Array(s.len); into.set(r.url, acc) }
    const ranges = r.functions.flatMap(fn => fn.ranges).sort((a, b) => (b.endOffset - b.startOffset) - (a.endOffset - a.startOffset))
    const paint = new Int32Array(s.len)
    for (const rg of ranges) paint.fill(rg.count, rg.startOffset, Math.min(rg.endOffset, s.len))
    for (let i = 0; i < s.len; i++) acc[i] += paint[i]
  }
}
export function loadCoverageDirs(dirs: string[]): Counts {
  const counts: Counts = new Map()
  for (const dir of dirs) {
    for (const f of readdirSync(dir)) {
      if (!f.endsWith(".json")) continue
      const j = JSON.parse(readFileSync(join(dir, f), "utf8"))
      const smc = j["source-map-cache"] ?? {}
      const result = (j.result as ScriptCov[]).filter(r => r.url.includes("/.upstream/app/") && smc[r.url])
      for (const r of result) registerScript(r.url, smc[r.url])
      addCoverage(counts, result)
    }
  }
  return counts
}

// original offset -> generated offset (first mapping at or after `start`, before `end`)
function srcLineStarts(text: string) { const s = [0]; for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) === 10) s.push(i + 1); return s }
function buildMappings(s: Script, origText: string) {
  const ls = srcLineStarts(origText)
  const out: [number, number][] = []
  tm.eachMapping(s.map, (m: any) => {
    if (m.originalLine == null) return
    out.push([ls[m.originalLine - 1] + m.originalColumn, s.lineStarts[m.generatedLine - 1] + m.generatedColumn])
  })
  out.sort((a, b) => a[0] - b[0] || a[1] - b[1])
  s.mappings = out
}
function genOffset(s: Script, start: number, end: number): number | null {
  const m = s.mappings!
  let lo = 0, hi = m.length
  while (lo < hi) { const mid = (lo + hi) >> 1; if (m[mid][0] < start) lo = mid + 1; else hi = mid }
  return lo < m.length && m[lo][0] < end ? m[lo][1] : null
}

// ---------- branches ----------
export type Arm = {
  file: string; line: number; kind: string; fn: string; start: number; end: number; lines: number
  count: number | null; parent: number; tag: "" | "visual" | "noncombat" | "unmapped"; text: string
  url: string; g: number; gb?: number // probe offsets in the transformed script (-1 module not loaded, -2 unmapped); gb: derived arm = c(g) - c(gb)
}
export function countOf(a: Arm, counts: Counts): number | null {
  if (a.g === -2 || a.gb === -2) return null
  const c = counts.get(a.url)
  const at = (g: number) => (g < 0 || !c ? 0 : c[g])
  return a.gb === undefined ? at(a.g) : Math.max(0, at(a.g) - at(a.gb))
}
export function evalArms(arms: Arm[], counts: Counts) { for (const a of arms) a.count = countOf(a, counts) }
const VISUAL = /^\s*(\/\/.*\n\s*)*((await\s+)?[\w.?!\[\]"'()]*?(broadcastAbility|broadcast|broadcastToSpectators|logger\.\w+|console\.\w+|onAbilityCast\?\.\w*|emit)\s*\()/

function analyzeFile(path: string): Arm[] {
  const text = readFileSync(path, "utf8")
  const url = "file://" + path
  const s = scripts.get(url)
  if (s && !s.mappings) buildMappings(s, text)
  const ast = oxc.parseSync(path, text, { lang: "ts", sourceType: "module" }).program
  const ls = srcLineStarts(text)
  const lineOf = (o: number) => { let lo = 0, hi = ls.length; while (lo < hi) { const m = (lo + hi) >> 1; if (ls[m] <= o) lo = m + 1; else hi = m } return lo }
  const rel = relative(upstream, path)
  const arms: Arm[] = []
  const probeAt = (start: number, end: number): number => {
    if (!s) return -1 // module never loaded
    const g = genOffset(s, start, end)
    return g == null ? -2 : g
  }
  const fnStack: string[] = []
  const armStack: number[] = []
  // inside callbacks/classes of effect kinds that only run outside fights (shop/pick phase)
  const NONCOMBAT_EFFECT = /^(OnItemDroppedEffect|OnStageStartEffect|OnChangePositionEffect|OnEvolutionEffect|OnSpotlightChangeEffect|OnGroundDiggingEffect|DojoTicketOnItemDroppedEffect|FishingRodEffect)$/
  let noncombatDepth = 0
  const add = (kind: string, node: any, probe: any = node, derived?: [number, number]): number => {
    const g = derived ? derived[0] : probeAt(probe.start, probe.end)
    const gb = derived ? derived[1] : undefined
    const c = g === -2 || gb === -2 ? null : 0
    const fn = fnStack.join(".") || "<module>"
    const body = text.slice(node.start, node.end)
    let tag: Arm["tag"] = c == null ? "unmapped" : ""
    const leaf = fnStack[fnStack.length - 1] ?? ""
    if (rel.endsWith("colyseus-models/pokemon.ts") && fnStack.length > 0 && !fnStack.some(f => POKEMON_COMBAT_FNS.test(f.replace(/^\w+#/, "")))) tag = "noncombat"
    if (rel.endsWith("colyseus-models/player.ts") && fnStack.some(f => PLAYER_NONCOMBAT_FNS.test(f.replace(/^\w+#/, "")))) tag = "noncombat"
    // fight end bookkeeping (player life/gold/missions): runs after the last traced frame, not part of the trace
    if (rel === "core/simulation.ts" && /^Simulation\.(onFinish|stop)\b/.test(fnStack.join("."))) tag = "noncombat"
    if (noncombatDepth > 0) tag = "noncombat"
    if (!tag && (isVisual(node) || fnStack.some(f => /^(broadcast\w*|onDamageDealtDps|update(Dps|Heal|Shield)Meter\w*)$/i.test(f)))) tag = "visual"
    void leaf
    arms.push({ file: rel, line: lineOf(node.start), kind, fn, start: node.start, end: node.end, lines: lineOf(node.end) - lineOf(node.start) + 1,
      count: c, url, g, gb, parent: armStack.length ? armStack[armStack.length - 1] : -1, tag, text: body.replace(/\s+/g, " ").slice(0, 120) })
    return arms.length - 1
  }
  const isVisual = (node: any): boolean => {
    const stmts = node.type === "BlockStatement" ? node.body : [node]
    if (!stmts.length) return false
    return stmts.every((st: any) => {
      const t = text.slice(st.start, st.end)
      if (st.type === "ExpressionStatement") return VISUAL.test(t)
      if (st.type === "BlockStatement") return isVisual(st)
      if (st.type === "IfStatement") return isVisual(st.consequent) && (!st.alternate || isVisual(st.alternate))
      return false
    })
  }
  const firstProbe = (node: any) => (node.type === "BlockStatement" && node.body.length ? node.body[0] : node)
  const nameOf = (n: any): string => n?.type === "Identifier" ? n.name : n?.type === "PrivateIdentifier" ? "#" + n.name : n?.type === "Literal" ? String(n.value) : "?"
  let classStack: string[] = []
  const visitChildren = (node: any) => {
    for (const key of Object.keys(node)) {
      if (key === "typeAnnotation" || key === "returnType" || key === "typeParameters" || key === "decorators") continue
      const v = node[key]
      if (Array.isArray(v)) v.forEach(x => x && typeof x.type === "string" && visit(x))
      else if (v && typeof v.type === "string") visit(v)
    }
  }
  const withArm = (idx: number, f: () => void) => { armStack.push(idx); f(); armStack.pop() }
  const visitFn = (name: string, fnNode: any) => {
    fnStack.push(name)
    const body = fnNode.body
    if (body && !(body.type === "BlockStatement" && body.body.length === 0)) {
      const idx = add("fn", body, body.type === "BlockStatement" ? (body.body.length ? body.body[0] : body) : body)
      withArm(idx, () => { for (const p of fnNode.params ?? []) visit(p); visit(body) })
    }
    fnStack.pop()
  }
  function visit(node: any): void {
    switch (node.type) {
      case "TSInterfaceDeclaration": case "TSTypeAliasDeclaration": case "TSDeclareFunction": case "TSModuleDeclaration": case "ImportDeclaration": return
      case "ClassDeclaration": case "ClassExpression": {
        classStack.push(node.id ? node.id.name : "<class>")
        fnStack.push(classStack[classStack.length - 1])
        const nc = NONCOMBAT_EFFECT.test(nameOf(node.superClass)) || NONCOMBAT_EFFECT.test(nameOf(node.id))
        if (nc) noncombatDepth++
        visitChildren(node)
        if (nc) noncombatDepth--
        fnStack.pop(); classStack.pop()
        return
      }
      case "NewExpression": {
        const nc = NONCOMBAT_EFFECT.test(nameOf(node.callee))
        if (nc) noncombatDepth++
        visitChildren(node)
        if (nc) noncombatDepth--
        return
      }
      case "MethodDefinition": {
        const nm = (node.kind === "get" ? "get " : node.kind === "set" ? "set " : "") + nameOf(node.key)
        visitFn(nm, node.value); return
      }
      case "PropertyDefinition": {
        if (node.value && (node.value.type === "ArrowFunctionExpression" || node.value.type === "FunctionExpression")) { visitFn(nameOf(node.key), node.value); return }
        if (node.value) visit(node.value)
        return
      }
      case "FunctionDeclaration": visitFn(node.id ? node.id.name : "<fn>", node); return
      case "FunctionExpression": case "ArrowFunctionExpression": visitFn("<anon@" + lineOf(node.start) + ">", node); return
      case "Property": {
        if (node.value && (node.value.type === "ArrowFunctionExpression" || node.value.type === "FunctionExpression")) { visitFn(nameOf(node.key), node.value); return }
        visitChildren(node); return
      }
      case "VariableDeclarator": {
        if (node.init && (node.init.type === "ArrowFunctionExpression" || node.init.type === "FunctionExpression")) { visitFn(nameOf(node.id), node.init); return }
        visitChildren(node); return
      }
      case "IfStatement": {
        visit(node.test)
        const ifProbe = probeAt(node.start, node.test.end)
        const t = add("then", node.consequent, firstProbe(node.consequent))
        withArm(t, () => visit(node.consequent))
        if (node.alternate) {
          const e = add("else", node.alternate, firstProbe(node.alternate))
          withArm(e, () => visit(node.alternate))
        } else {
          add("else-implicit", node, node.test, [ifProbe, arms[t].g])
          arms[arms.length - 1].text = "(no else) " + arms[arms.length - 1].text
        }
        return
      }
      case "ConditionalExpression": {
        visit(node.test)
        const a = add("cond-true", node.consequent); withArm(a, () => visit(node.consequent))
        const b = add("cond-false", node.alternate); withArm(b, () => visit(node.alternate))
        return
      }
      case "LogicalExpression": {
        visit(node.left)
        const lp = probeAt(node.left.start, node.left.end)
        const r = add("logic-right:" + node.operator, node.right); withArm(r, () => visit(node.right))
        add("logic-short:" + node.operator, node, node.left, [lp, arms[r].g])
        return
      }
      case "AssignmentExpression": {
        if (["&&=", "||=", "??="].includes(node.operator)) {
          visit(node.left)
          const r = add("logic-right:" + node.operator, node.right); withArm(r, () => visit(node.right))
          return
        }
        visitChildren(node); return
      }
      case "SwitchStatement": {
        visit(node.discriminant)
        for (const c of node.cases) {
          if (c.test) visit(c.test)
          if (!c.consequent.length) continue
          const i = add(c.test ? "case" : "default", { ...c, start: c.start, end: c.end }, c.consequent[0])
          arms[i].text = text.slice(c.start, Math.min(c.end, c.start + 120)).replace(/\s+/g, " ")
          withArm(i, () => c.consequent.forEach(visit))
        }
        return
      }
      case "TryStatement": {
        visit(node.block)
        if (node.handler) { const i = add("catch", node.handler.body, firstProbe(node.handler.body)); withArm(i, () => visit(node.handler.body)) }
        if (node.finalizer) visit(node.finalizer)
        return
      }
      case "ForStatement": case "ForInStatement": case "ForOfStatement": case "WhileStatement": case "DoWhileStatement": {
        for (const k of ["init", "left", "right", "test", "update"]) if (node[k]) visit(node[k])
        const i = add("loop", node.body, firstProbe(node.body)); withArm(i, () => visit(node.body))
        return
      }
      default: visitChildren(node)
    }
  }
  visit(ast)
  return arms
}

export function buildArms(): Arm[] {
  const all: Arm[] = []
  for (const f of scopeFiles()) {
    const arms = analyzeFile(f)
    const base = all.length
    all.push(...arms.map(a => ({ ...a, parent: a.parent < 0 ? -1 : a.parent + base })))
  }
  return all
}
export const isPseudo = (a: Arm) => a.kind.startsWith("logic-short") || a.kind === "else-implicit"
export type FileStats = { arms: number; covered: number; armsCombat: number; coveredCombat: number; blocks: number; blocksCovered: number }
export function stats(all: Arm[]) {
  const perFile: Record<string, FileStats> = {}
  const tot: FileStats = { arms: 0, covered: 0, armsCombat: 0, coveredCombat: 0, blocks: 0, blocksCovered: 0 }
  for (const a of all) {
    const st = (perFile[a.file] ??= { arms: 0, covered: 0, armsCombat: 0, coveredCombat: 0, blocks: 0, blocksCovered: 0 })
    const hit = (a.count ?? 0) > 0 ? 1 : 0
    for (const t of [st, tot]) {
      t.arms++; t.covered += hit
      if (a.tag === "") { t.armsCombat++; t.coveredCombat += hit; if (!isPseudo(a)) { t.blocks++; t.blocksCovered += hit } }
    }
  }
  // maximal uncovered code blocks: count 0, parent covered (or top level), combat, not a pseudo-arm
  const roots = all.filter(a => a.tag === "" && a.count === 0 && !isPseudo(a) && (a.parent < 0 || (all[a.parent].count ?? 0) > 0))
  return { perFile, tot, roots }
}

if (require.main === module) {
  // --before=<dirs> (baseline) and --cov=<dirs> (everything incl. new cases); all dirs are loaded first so
  // every script's source map is known before the arms are built
  const beforeDirs = (args.before ?? "").split(",").filter(Boolean)
  const before = loadCoverageDirs(beforeDirs)
  const after = loadCoverageDirs(covDirs)
  const all = buildArms()
  const pct = (a: number, b: number) => (b ? (100 * a / b).toFixed(1) : "-") + "%"
  const report: any = { covDirs, beforeDirs }
  let beforeStats: ReturnType<typeof stats> | null = null
  if (beforeDirs.length) {
    evalArms(all, before)
    beforeStats = stats(all)
    report.beforeCounts = all.map(a => a.count)
  }
  evalArms(all, after)
  const st = stats(all)
  const line = (name: string, t: FileStats) => `${name}: combat arms ${t.coveredCombat}/${t.armsCombat} (${pct(t.coveredCombat, t.armsCombat)}), code blocks ${t.blocksCovered}/${t.blocks} (${pct(t.blocksCovered, t.blocks)})`
  if (beforeStats) console.log(line("before", beforeStats.tot))
  console.log(line(beforeStats ? "after" : "coverage", st.tot))
  console.log(`uncovered root blocks: ${st.roots.length} (${st.roots.reduce((s, a) => s + a.lines, 0)} lines); unmapped arms: ${all.filter(a => a.tag === "unmapped").length}`)
  Object.assign(report, {
    totals: st.tot, perFile: st.perFile, beforeTotals: beforeStats?.tot, beforePerFile: beforeStats?.perFile,
    uncoveredRoots: st.roots.map(a => ({ file: a.file, line: a.line, lines: a.lines, kind: a.kind, fn: a.fn, text: a.text })),
    arms: all.map(a => [a.file, a.line, a.kind, a.fn, a.count, a.tag, a.lines])
  })
  if (args.out) writeFileSync(args.out, JSON.stringify(report))
  if (args.txt) {
    const lines = st.roots.sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line).map(a => `${a.file}:${a.line}\t${a.lines}\t${a.kind}\t${a.fn}\t${a.text}`)
    writeFileSync(args.txt, lines.join("\n") + "\n")
  }
}
