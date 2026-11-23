import { createServer, type IncomingMessage, type ServerResponse } from 'node:http'
import { readFile, readdir, writeFile } from 'node:fs/promises'
import { createHash, randomUUID } from 'node:crypto'
import { homedir } from 'node:os'
import { basename, extname, join } from 'node:path'
import { fight, makeBotSide } from './engine'
import { prepare, type Action } from './preparation'
import { readScenarios } from './replays'
import type { Bot, Scenario, Side } from './types'

const official = 'https://pokemon-auto-chess.com'
const cachePath = '.bot-cache.json'
type Episode = {
  scenario: Scenario
  opponent: Side
  seed: number
  playerWasRed: boolean
  actions: Action[]
  done: boolean
}
const episodes = new Map<string, Episode>()
const scenarios = new Map<string, Scenario>()
const staticFiles: Record<string, string> = {
  '/': 'index.html', '/app.js': 'app.js', '/style.css': 'style.css'
}
let bots: Bot[] = []

async function officialJson(path: string) {
  const response = await fetch(official + path, { signal: AbortSignal.timeout(8000) })
  if (!response.ok) throw new Error('Bot catalog returned HTTP ' + response.status)
  return response.json()
}

async function loadBots() {
  try {
    const catalog = await officialJson('/bots?approved=true') as Bot[]
    const selected = catalog.filter(b => Number.isFinite(b.elo))
      .sort((a, b) => Math.abs(a.elo - 1250) - Math.abs(b.elo - 1250)).slice(0, 8)
    const downloaded = await Promise.allSettled(selected.map(b => officialJson('/bots/' + encodeURIComponent(b.id))))
    const valid = downloaded.flatMap(result => result.status === 'fulfilled' && Array.isArray(result.value.steps) ? [result.value as Bot] : [])
    if (!valid.length) throw new Error('No bot boards returned')
    bots = valid
    await writeFile(cachePath, JSON.stringify(bots))
  } catch (error) {
    try { bots = JSON.parse(await readFile(cachePath, 'utf8')) }
    catch { console.warn('Community opponents unavailable:', (error as Error).message) }
  }
}

async function loadReplay(file: string | Uint8Array, label: string) {
  const bytes = typeof file === 'string' ? await readFile(file) : file
  const key = createHash('sha256').update(bytes).digest('hex').slice(0, 20)
  if ([...scenarios.keys()].some(id => id.startsWith(key + '-'))) return 0
  const rounds = await readScenarios(bytes, key, label)
  if (scenarios.size + rounds.length > 500) throw new Error('Restart the lab to clear older imports.')
  if (!rounds.length) throw new Error('This replay does not contain a player-versus-player fight.')
  rounds.forEach(round => scenarios.set(round.id, round))
  return rounds.length
}

function addStarterRounds() {
  if (scenarios.size || bots.length < 2) return
  for (const stage of [12, 22, 26]) {
    const player = makeBotSide(bots[0], stage)
    const opponent = makeBotSide(bots[1], stage)
    if (!player || !opponent) continue
    const scenario: Scenario = {
      id: 'starter-' + stage, label: 'Starter exercises', stage, hp: 50, gold: 50,
      player, opponent, xp: 0, freeRolls: 0, additions: [],
      shop: Array(6).fill('DEFAULT'), original: 'UNKNOWN', weather: '', rule: null, playerWasRed: false
    }
    scenarios.set(scenario.id, scenario)
  }
}

function summary() {
  return [...scenarios.values()].map(s => ({
    id: s.id, label: s.label, stage: s.stage, hp: s.hp, gold: s.gold, opponent: s.opponent.name, original: s.original
  }))
}

function getScenario(key: unknown) {
  const scenario = typeof key === 'string' ? scenarios.get(key) : undefined
  if (!scenario) throw new Error('Select a replay round.')
  return scenario
}

function lookupOpponent(scenario: Scenario, mode: string) {
  if (mode === 'self') return scenario.player
  if (mode === 'recorded') return scenario.opponent
  if (mode.startsWith('mirror:')) return getScenario(mode.slice(7)).player
  const bot = bots.find(b => b.id === mode)
  const side = bot && makeBotSide(bot, scenario.stage)
  if (!side) throw new Error('This opponent has no board at the selected stage.')
  return side
}

function seedOf(value: unknown) {
  return typeof value === 'number' && Number.isSafeInteger(value) ? value >>> 0 : 2026
}

function json(response: ServerResponse, value: unknown, status = 200) {
  response.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store' })
  response.end(JSON.stringify(value))
}

async function readBody(request: IncomingMessage, limit: number) {
  const chunks: Buffer[] = []
  let size = 0
  for await (const chunk of request) {
    size += chunk.length
    if (size > limit) throw new Error('The upload exceeds the size limit.')
    chunks.push(chunk)
  }
  return Buffer.concat(chunks)
}

function observe(ep: Episode) {
  const prep = prepare(ep.scenario, ep.actions, ep.seed)
  return {
    ...prep, stage: ep.scenario.stage, hp: ep.scenario.hp,
    opponent: ep.opponent, seed: ep.seed, steps: ep.actions.length,
    legalActions: ep.done ? [] : prep.legalActions
  }
}

async function serve(request: IncomingMessage, response: ServerResponse) {
  const url = new URL(request.url ?? '/', 'http://localhost')
  const path = url.pathname
  const method = request.method
  if (method === 'GET' && path in staticFiles) {
    const file = staticFiles[path]
    const mime: Record<string, string> = { '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript' }
    response.writeHead(200, { 'Content-Type': mime[extname(file)] + '; charset=utf-8' })
    response.end(await readFile(join('public', file)))
    return
  }
  if (method === 'GET' && path === '/api/catalog') {
    return json(response, { rounds: summary(), bots: bots.map(({ id, name, author, elo }) => ({ id, name, author, elo })) })
  }
  if (method === 'GET' && path === '/api/setup') {
    const scenario = getScenario(url.searchParams.get('id'))
    return json(response, { scenario, opponent: lookupOpponent(scenario, url.searchParams.get('opponent') ?? 'recorded') })
  }
  if (method === 'POST' && path === '/api/import') {
    const data = await readBody(request, 30 * 1024 * 1024)
    const label = basename(url.searchParams.get('name') ?? 'Imported replay').slice(0, 80)
    return json(response, { imported: await loadReplay(data, label) })
  }
  if (method === 'POST' && ['/api/compare','/api/preview','/api/reset','/api/step'].includes(path)) {
    const data = JSON.parse((await readBody(request, 100_000)).toString())
    if (path === '/api/step') {
      const ep = episodes.get(data.episode)
      if (!ep || ep.done) throw new Error('Start a fresh episode.')
      const current = observe(ep)
      if (!data.action || typeof data.action !== 'object') throw new Error('Choose an action.')
      const action = current.legalActions.find(candidate =>
        Object.entries(candidate).every(([key, value]) => data.action[key] === value)
      )
      if (!action) throw new Error('Choose an action from legalActions.')
      if (action.type !== 'fight') {
        if (ep.actions.length >= 150) throw new Error('Fight or reset the episode.')
        const next = { ...ep, actions: [...ep.actions, action] }
        const observation = observe(next)
        episodes.set(data.episode, next)
        return json(response, { observation, reward: 0, terminated: false })
      }
      const result = fight(ep.scenario, current.player, ep.opponent, ep.seed, ep.playerWasRed)
      const baseline = fight(ep.scenario, ep.scenario.player, ep.opponent, ep.seed, ep.playerWasRed)
      ep.done = true
      return json(response, {
        observation: { ...current, legalActions: [] }, result, baseline,
        reward: result.hpSwing - baseline.hpSwing, terminated: true
      })
    }

    const scenario = getScenario(data.id)
    const mode = typeof data.opponent === 'string' ? data.opponent : 'recorded'
    const opponent = lookupOpponent(scenario, mode)
    const seed = seedOf(data.seed)
    const playerWasRed = mode === 'recorded' && scenario.playerWasRed
    if (path === '/api/reset') {
      if (episodes.size >= 128) episodes.delete(episodes.keys().next().value!)
      const id = randomUUID()
      const ep = { scenario, opponent, seed, playerWasRed, actions: [], done: false }
      episodes.set(id, ep)
      return json(response, { episode: id, observation: observe(ep) })
    }

    const actions = data.actions ?? []
    if (!Array.isArray(actions) || actions.length > 150) throw new Error('Reset the board before adding more actions.')
    const prep = prepare(scenario, actions, seed)
    if (path === '/api/preview') return json(response, prep)
    if (!prep.active) throw new Error('Field at least one unit to fight.')
    const count = Number.isInteger(data.trials) ? Math.max(1, Math.min(data.trials, 12)) : 5
    const trials = Array.from({ length: count }, (_, i) => {
      const baseline = fight(scenario, scenario.player, opponent, (seed + i) >>> 0, playerWasRed)
      const result = actions.length ? fight(scenario, prep.player, opponent, (seed + i) >>> 0, playerWasRed) : baseline
      return { baseline, result }
    })
    return json(response, { trials, gold: prep.gold })
  }
  json(response, { error: 'Route not found.' }, 404)
}

async function main() {
  const files = process.argv.slice(2)
  if (!files.length) {
    const downloads = join(homedir(), 'Downloads')
    const local = await readdir(downloads).catch(() => [])
    files.push(...local.filter(name => /^replay-[\w.-]+\.colreplay$/.test(name)).sort().reverse().slice(0, 5)
      .map(name => join(downloads, name)))
  }
  await Promise.allSettled([loadBots(), (async () => {
    for (const file of files) {
      try {
        const name = basename(file, '.colreplay')
        const matchTime = new Date(name.slice(7).replace(/T(\d{2})-(\d{2})-(\d{2})-(\d{3})Z$/, 'T$1:$2:$3.$4Z'))
        const label = Number.isNaN(+matchTime) ? name : matchTime.toLocaleString('en-US', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })
        await loadReplay(file, label)
      } catch (error) {
        console.warn('Could not load ' + basename(file) + ': ' + (error as Error).message)
      }
    }
  })()])
  addStarterRounds()
  const port = Number(process.env.PAC_LAB_PORT ?? 47832)
  createServer((request, response) => {
    // A local page can use the service without exposing replay state to other websites.
    const origin = request.headers.origin
    const allowedHosts = ['127.0.0.1:' + port, 'localhost:' + port]
    if (!allowedHosts.includes(request.headers.host ?? '') || (origin && !allowedHosts.includes(origin.replace(/^http:\/\//, '')))) {
      json(response, { error: 'Open Practice Lab on localhost.' }, 403)
      return
    }
    serve(request, response).catch(error => json(response, { error: (error as Error).message }, 400))
  }).listen(port, '127.0.0.1', () => {
    console.log('Practice Lab · http://127.0.0.1:' + port)
    console.log(scenarios.size + ' replay rounds · ' + bots.length + ' community opponents')
    if (process.env.PAC_LAB_OPEN === '1' && process.platform === 'darwin') {
      import('node:child_process').then(({ execFile }) => execFile('open', ['http://127.0.0.1:' + port]))
    }
  })
}

main().catch(error => {
  console.error(error)
  process.exitCode = 1
})
