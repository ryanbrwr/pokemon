import { SchemaSerializer } from './.upstream/node_modules/@colyseus/sdk'
import { decodeReplayV1 } from './.upstream/app/public/src/game/replay-format'
import { ExpTable } from './.upstream/app/config/game/experience'
import type { Scenario, Side, Unit } from './types'

const stats = ['hp','maxHP','atk','def','speDef','speed','ap','luck','range','maxPP','critChance','critPower','shield','pp']
const extras = ['shiny','emotion','tm','stacks','evolutionTimer','additional','meal','action','skydive']
const list = (value: any): any[] => Array.from(value ?? [])

export function captureSide(player: any): Side {
  const units: Unit[] = []
  player.board.forEach((p: any, key: string) => units.push({
    id: key,
    name: p.name,
    x: p.positionX,
    y: p.positionY,
    stars: p.stars,
    items: list(p.items),
    types: list(p.types),
    dishes: list(p.dishes),
    skill: p.skill,
    passive: p.passive,
    stats: Object.fromEntries(stats.filter(k => typeof p[k] === 'number').map(k => [k, p[k]])),
    values: Object.fromEntries(extras.filter(k => ['number','string','boolean'].includes(typeof p[k])).map(k => [k, p[k]]))
  }))
  return {
    name: player.name,
    elo: player.elo,
    role: player.role,
    items: list(player.items),
    lightX: player.lightX,
    lightY: player.lightY,
    level: player.experienceManager?.level,
    region: player.map,
    fairyWands: list(player.fairyWands),
    bonuses: list(player.bonusSynergies),
    units
  }
}

export type Decision = {
  stage: number
  type: 'reroll' | 'xp' | 'equip'
  goldBefore: number
  goldAfter: number
  shopBefore?: string[]
  levelBefore?: number
  levelAfter?: number
  item?: string
  unit?: string
  onBench?: boolean
}

type Prep = {
  stage: number
  gold: number
  rerolls: number
  level: number
  cumulativeXP: number
  shop: string[]
  items: string[]
  held: Map<string, { name: string; y: number; items: string[] }>
}

function prepSnapshot(player: any, stage: number): Prep {
  const level = player.experienceManager?.level ?? 2
  let cumulativeXP = player.experienceManager?.experience ?? 0
  for (let i = 2; i < level; i++) cumulativeXP += ExpTable[i] ?? 0
  const held: Prep['held'] = new Map()
  player.board.forEach((unit: any) => held.set(unit.id, { name: unit.name, y: unit.positionY, items: list(unit.items) }))
  return { stage, gold: player.money, rerolls: player.gameStats?.rerollCount ?? 0,
    level, cumulativeXP, held, shop: list(player.shop), items: list(player.items) }
}

function diffPrep(before: Prep, after: Prep, output: Decision[]) {
  if (before.stage !== after.stage) return
  const fields = { stage: after.stage, goldBefore: before.gold, goldAfter: after.gold }
  if (after.rerolls === before.rerolls + 1) output.push({ ...fields, type: 'reroll', shopBefore: before.shop })
  const xp = after.cumulativeXP - before.cumulativeXP
  if (xp > 0 && xp <= 4 && before.gold - after.gold === 4 && before.rerolls === after.rerolls) {
    output.push({ ...fields, type: 'xp', levelBefore: before.level, levelAfter: after.level, shopBefore: before.shop })
  }
  for (const [id, unit] of after.held) {
    const oldUnit = before.held.get(id)
    if (!oldUnit) continue
    for (const item of unit.items) {
      if (!oldUnit.items.includes(item)
        && before.items.filter(it => it === item).length > after.items.filter(it => it === item).length) {
        output.push({ ...fields, type: 'equip', item, unit: unit.name, onBench: unit.y === 0 })
      }
    }
  }
}

export async function readScenarios(bytes: Uint8Array, key: string, label: string, decisions?: Decision[]) {
  const replay = decodeReplayV1(bytes)
  const serializer = new SchemaSerializer()
  const scenarios = new Map<number, Scenario>()
  let prep: Prep | undefined
  for (const frame of replay.frames) {
    if (frame.kind === 'message') continue
    const offsets = { offset: frame.offset ?? 1 }
    if (frame.kind === 'handshake') {
      serializer.handshake(frame.bytes!, offsets)
      continue
    }
    if (frame.kind === 'state') serializer.setState(frame.bytes!, offsets)
    else serializer.patch(frame.bytes!, offsets)
    const state: any = serializer.getState()
    const me = state.players?.get(replay.viewerUid)
    if (decisions) {
      if (me && state.phase === 0) {
        const next = prepSnapshot(me, state.stageLevel)
        if (prep) diffPrep(prep, next, decisions)
        prep = next
      } else prep = undefined
    }
    if (!me || state.phase !== 1) continue
    const stage = state.stageLevel
    const previous = scenarios.get(stage)
    if (previous) {
      const result = me.history?.[stage - 1]
      if (result) previous.original = result.result
      previous.hpAfter = me.life
      continue
    }
    if (me.life <= 0) continue
    const sim = state.simulations?.get(me.simulationId)
    if (!sim?.started || !sim.blueTeam?.size || !sim.redTeam?.size) continue
    const playerWasRed = sim.redPlayerId === me.id
    const opponent = state.players.get(playerWasRed ? sim.bluePlayerId : sim.redPlayerId)
    if (!opponent) continue
    scenarios.set(stage, {
      id: key + '-' + stage,
      label,
      stage,
      hp: me.life,
      gold: me.money,
      shop: list(me.shop),
      xp: me.experienceManager?.experience ?? 0,
      freeRolls: me.shopFreeRolls ?? 0,
      additions: list(state.additionalPokemons),
      player: captureSide(me),
      opponent: captureSide(opponent),
      original: 'UNKNOWN',
      weather: sim.weather,
      rule: state.specialGameRule || null,
      playerWasRed
    })
  }
  return [...scenarios.values()]
}
