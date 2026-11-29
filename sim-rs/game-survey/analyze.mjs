// Turns the survey run (see survey-entry.ts) into sim-rs/game-parity-survey.json:
// every upstream function self-play executed, with call counts (V8 precise coverage),
// self / inclusive CPU (cpuprofile), file, line and size, grouped by subsystem.
//
//   node sim-rs/game-survey/analyze.mjs <scratch dir with cov/ prof/ counts/ survey.cjs> > sim-rs/game-parity-survey.json
import { readFileSync, readdirSync, statSync } from "node:fs"
import { SourceMap } from "node:module"
import { join, resolve } from "node:path"

const dirs = process.argv.slice(2).map(d => resolve(d)) // several runs of the SAME bundle may be merged
const dir = dirs[0]
const bundlePath = join(dir, "survey.cjs")
const bundle = readFileSync(bundlePath, "utf8")
const map = new SourceMap(JSON.parse(readFileSync(bundlePath + ".map", "utf8")))
const lineStarts = [0]
for (let i = 0; i < bundle.length; i++) if (bundle.charCodeAt(i) === 10) lineStarts.push(i + 1)
const lineOf = (offset) => {
  let lo = 0, hi = lineStarts.length - 1
  while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (lineStarts[mid] <= offset) lo = mid; else hi = mid - 1 }
  return [lo, offset - lineStarts[lo]]
}
const UP = ".full-upstream/app/"
const srcText = new Map()
const srcOffset = (file, line, col) => {
  // byte offset of (1-based line, 0-based col) in the original upstream file
  let t = srcText.get(file)
  if (t === undefined) {
    try { const txt = readFileSync(join(upRootEarly, file), "utf8"); const ls = [0]; for (let i = 0; i < txt.length; i++) if (txt.charCodeAt(i) === 10) ls.push(i + 1); t = ls } catch { t = null }
    srcText.set(file, t)
  }
  return t && t[line - 1] !== undefined ? t[line - 1] + col : null
}
const upRootEarly = new URL("../../.upstream/app/", import.meta.url).pathname
const original = (line, col) => {
  const e = map.findEntry(line, col)
  if (!e || !e.originalSource) return null
  const src = e.originalSource.replace(/^file:\/\//, "")
  const i = src.indexOf(UP)
  if (i >= 0) return { file: src.slice(i + UP.length), line: e.originalLine + 1, col: e.originalColumn, upstream: true }
  const lab = src.indexOf("pokemon-auto-chess-lab/")
  return { file: lab >= 0 ? src.slice(lab + "pokemon-auto-chess-lab/".length) : src, line: e.originalLine + 1, upstream: false }
}

// ---- subsystem classification (non-combat first; combat = already ported in sim-rs)
const combat = [/^core\/(simulation|pokemon-entity|pokemon-state|attacking-state|moving-state|idle-state|board|simulation-command|dps|abilities\/|effects\/)/,
  /^models\/colyseus-models\/(status|count)\.ts/, /^utils\/(distance|orientation|pathfind)\.ts/]
const excluded = [/^public\//, /^models\/mongo-models\//, /^services\//, /^views\//, /^rooms\/(lobby|preparation|custom-lobby|after-game)-/,
  /^rooms\/commands\/(lobby|preparation|tournament)-commands/, /^core\/(pending-game-manager|tournament-logic|elo|credits|collection)\.ts/, /^metrics\.ts/]
const subsystem = (file) => {
  if (excluded.some(r => r.test(file))) return "excluded"
  if (combat.some(r => r.test(file))) return "combat (ported)"
  if (/^rooms\/commands\/game-commands/.test(file)) return "game-commands"
  if (/^rooms\/game-room/.test(file)) return "game-room"
  if (/^rooms\/states\/game-state/.test(file)) return "game-state"
  if (/^models\/colyseus-models\/pokemon\.ts/.test(file)) return "pokemon-models"
  if (/^models\/colyseus-models\/player\.ts/.test(file)) return "player"
  if (/^models\/colyseus-models\/synergies/.test(file)) return "synergies"
  if (/^models\/shop|^models\/pool|^utils\/shop/.test(file)) return "shop"
  if (/^core\/mini-game|^models\/colyseus-models\/(pokemon-avatar|floating-item|portal)/.test(file)) return "mini-game"
  if (/^core\/(matchmaking)/.test(file)) return "matchmaking"
  if (/^models\/pve-stages|^models\/pokemon-factory/.test(file)) return "pve+factory"
  if (/^core\/(evolution-rules|evolution-logic)|^models\/colyseus-models\/(experience-manager)|^types\/EvolutionRules|^core\/evolution/.test(file)) return "evolution+xp"
  if (/^core\/(bot|bot-logic|bot-manager)/.test(file)) return "bots"
  if (/^models\/precomputed|^models\/precomputed\//.test(file)) return "precomputed-data"
  if (/^core\/(eggs|flower-pots|dishes|berries|expeditions|town-encounters|scribbles|dojo|wanderers)|^models\/(expeditions|titles)/.test(file)) return "side-systems"
  if (/^config\//.test(file)) return "config"
  if (/^types\//.test(file)) return "types/enums"
  if (/^utils\//.test(file)) return "utils"
  return "other"
}

// ---- coverage: exact call counts per function (sum over processes)
const funcs = new Map() // key -> record
const depText = new Map(), depFuncs = new Map()
const keyOf = (o) => o.file + ":" + o.line + ":" + o.name
for (const [d, f] of dirs.flatMap(d => readdirSync(join(d, "cov")).map(f => [d, f]))) {
  const cov = JSON.parse(readFileSync(join(d, "cov", f), "utf8"))
  // dependencies whose behaviour the port must reproduce (physics of the town carousel)
  for (const dep of cov.result.filter(r => r.url.includes("/node_modules/matter-js/"))) {
    const path = dep.url.replace(/^file:\/\//, "")
    const txt = depText.get(path) ?? readFileSync(path, "utf8"); depText.set(path, txt)
    for (const fn of dep.functions) {
      const r = fn.ranges[0]
      if (!r.count || !fn.functionName || /webpack/.test(fn.functionName)) continue // module wrappers
      const line = txt.slice(0, r.startOffset).split("\n").length
      const k = "matter-js:" + line + ":" + (fn.functionName || "<anonymous>")
      const rec = depFuncs.get(k) ?? { file: "node_modules/matter-js/build/matter.js", name: fn.functionName || "<anonymous>", line, bytes: r.endOffset - r.startOffset, calls: 0 }
      rec.calls += r.count
      depFuncs.set(k, rec)
    }
  }
  const script = cov.result.find(r => r.url.endsWith("/survey.cjs"))
  if (!script) continue
  for (const fn of script.functions) {
    const r = fn.ranges[0]
    if (!r.count || r.endOffset - r.startOffset >= bundle.length - 10) continue
    const [l, c] = lineOf(r.startOffset)
    const o = original(l, c)
    if (!o) continue
    const name = fn.functionName || "<anonymous>"
    if (/\.ts$|^init_|^__/.test(name)) continue // esbuild module wrappers / helpers
    const k = keyOf({ ...o, name })
    let bytes = r.endOffset - r.startOffset, start = null
    if (o.upstream) {
      const [el, ec] = lineOf(r.endOffset - 1)
      const oe = original(el, ec)
      start = srcOffset(o.file, o.line, o.col)
      const end = oe && oe.file === o.file ? srcOffset(oe.file, oe.line, oe.col) : null
      if (start !== null && end !== null && end >= start) bytes = end - start + 1
    }
    const rec = funcs.get(k) ?? { file: o.file, name, line: o.line, upstream: o.upstream, bytes, start, calls: 0, selfMs: 0, totalMs: 0 }
    rec.calls += r.count
    funcs.set(k, rec)
  }
}

// ---- cpuprofile: self and inclusive time per function
let profiledMs = 0, idleMs = 0
const otherCpu = {}
const fileCpu = new Map()
for (const [d, f] of dirs.flatMap(d => readdirSync(join(d, "prof")).map(f => [d, f]))) {
  const prof = JSON.parse(readFileSync(join(d, "prof", f), "utf8"))
  const byId = new Map(prof.nodes.map(n => [n.id, n]))
  const parent = new Map()
  for (const n of prof.nodes) for (const c of n.children ?? []) parent.set(c, n.id)
  const keyCache = new Map()
  const nodeKey = (n) => {
    if (keyCache.has(n.id)) return keyCache.get(n.id)
    let k = null
    const cf = n.callFrame
    if (cf.url.endsWith("/survey.cjs") && cf.lineNumber >= 0) {
      const o = original(cf.lineNumber, cf.columnNumber)
      if (o) {
        k = keyOf({ ...o, name: cf.functionName || "<anonymous>" })
        if (!funcs.has(k)) funcs.set(k, { file: o.file, name: cf.functionName || "<anonymous>", line: o.line, upstream: o.upstream, bytes: 0, calls: 0, selfMs: 0, totalMs: 0 })
      }
    }
    keyCache.set(n.id, k)
    return k
  }
  const idle = prof.nodes.filter(n => n.callFrame.functionName === "(idle)").map(n => n.id)
  const dts = prof.timeDeltas
  for (let i = 0; i < prof.samples.length; i++) {
    const dt = (dts[i + 1] ?? dts[i] ?? 0) / 1000
    profiledMs += dt
    let id = prof.samples[i]
    if (idle.includes(id)) { idleMs += dt; continue }
    const first = nodeKey(byId.get(id))
    if (first) funcs.get(first).selfMs += dt
    else {
      const cf = byId.get(id).callFrame
      const m = cf.url.match(/node_modules\/((?:@[^/]+\/)?[^/]+)/)
      const cat = m ? "node_modules:" + m[1] : cf.url.endsWith("/survey.cjs") ? "bundle:unmapped" : cf.url ? "node-internal" : cf.functionName
      otherCpu[cat] = (otherCpu[cat] ?? 0) + dt
    }
    const seen = new Set()
    const seenFiles = new Set()
    while (id !== undefined) {
      const k = nodeKey(byId.get(id))
      if (k && !seen.has(k)) { seen.add(k); funcs.get(k).totalMs += dt; seenFiles.add(funcs.get(k).file) }
      id = parent.get(id)
    }
    for (const file of seenFiles) fileCpu.set(file, (fileCpu.get(file) ?? 0) + dt)
  }
}

// ---- command counts from the hook
const commands = {}, updatesByPhase = {}, counters = {}
for (const [d, f] of dirs.flatMap(d => readdirSync(join(d, "counts")).map(f => [d, f]))) {
  const c = JSON.parse(readFileSync(join(d, "counts", f), "utf8"))
  for (const [src, dst] of [[c.commands, commands], [c.updatesByPhase, updatesByPhase], [c.counters, counters]]) {
    for (const [k, v] of Object.entries(src)) dst[k] = (dst[k] ?? 0) + v
  }
}

const upRoot = new URL("../../.upstream/app/", import.meta.url).pathname
const fileSize = (file) => { try { return statSync(join(process.env.PAC_UPSTREAM ?? upRoot, file)).size } catch { return null } }
const round = (v) => Math.round(v * 10) / 10
const all = [...funcs.values()].filter(f => f.calls > 0 || f.selfMs > 0)
const upstream = all.filter(f => f.upstream)
const files = new Map()
for (const f of upstream) {
  const rec = files.get(f.file) ?? { file: f.file, subsystem: subsystem(f.file), bytes: fileSize(f.file), reachedFunctions: 0, reachedBytes: 0, calls: 0, selfMs: 0, inclusiveMs: 0 }
  rec.reachedFunctions++
  ;(rec.spans ??= []).push(f.start == null ? null : [f.start, f.start + f.bytes])
  rec.calls += f.calls
  rec.selfMs += f.selfMs
  files.set(f.file, rec)
}
for (const rec of files.values()) {
  rec.inclusiveMs = round(fileCpu.get(rec.file) ?? 0); rec.selfMs = round(rec.selfMs)
  const spans = rec.spans.filter(Boolean).sort((a, b) => a[0] - b[0])
  let covered = 0, end = -1
  for (const [a, b] of spans) { if (b <= end) continue; covered += b - Math.max(a, end); end = b }
  rec.reachedBytes = covered
  delete rec.spans
}
const subsystems = {}
for (const rec of files.values()) {
  const s = subsystems[rec.subsystem] ??= { files: 0, bytes: 0, reachedBytes: 0, reachedFunctions: 0, calls: 0, selfMs: 0 }
  s.files++; s.bytes += rec.bytes ?? 0; s.reachedBytes += rec.reachedBytes; s.reachedFunctions += rec.reachedFunctions; s.calls += rec.calls; s.selfMs = round(s.selfMs + rec.selfMs)
}
const harnessSelf = round(all.filter(f => !f.upstream).reduce((s, f) => s + f.selfMs, 0))
console.log(JSON.stringify({
  generated: new Date().toISOString(),
  method: "V8 precise coverage (exact call counts) + --cpu-prof (1 ms samples) of headless self-play (full-match/self-play.ts, craft-v6 vs craft-v6) bundled with sim-rs/game-survey/survey-entry.ts; offsets mapped to upstream sources through the esbuild source map. Sizes: file bytes on disk; function bytes = bundled (type-stripped) span.",
  run: { profiledMs: round(profiledMs), idleMs: round(idleMs), busyMs: round(profiledMs - idleMs), labHarnessSelfMs: harnessSelf,
    upstreamSelfMs: round(upstream.reduce((s, f) => s + f.selfMs, 0)),
    otherSelfMs: Object.fromEntries(Object.entries(otherCpu).map(([k, v]) => [k, round(v)]).sort((a, b) => b[1] - a[1]).slice(0, 15)), commands, updatesByPhase: { PICK: updatesByPhase[0], FIGHT: updatesByPhase[1], TOWN: updatesByPhase[2] }, counters },
  subsystems: Object.fromEntries(Object.entries(subsystems).sort((a, b) => b[1].selfMs - a[1].selfMs)),
  files: [...files.values()].sort((a, b) => b.selfMs - a.selfMs || b.calls - a.calls),
  dependencies: { "matter-js@0.20.0": { reachedFunctions: depFuncs.size, reachedBytes: [...depFuncs.values()].reduce((s, f) => s + f.bytes, 0),
    selfMs: round(otherCpu["node_modules:matter-js"] ?? 0),
    functions: [...depFuncs.values()].sort((a, b) => a.line - b.line) } },
  functions: upstream.map(f => ({ ...f, upstream: undefined, start: undefined, subsystem: subsystem(f.file), selfMs: round(f.selfMs), totalMs: round(f.totalMs) }))
    .sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line),
}, null, 1))
