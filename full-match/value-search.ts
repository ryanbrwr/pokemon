import { readFileSync } from "node:fs"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { ItemComponents } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import type { TrainingRoom } from "./room"
import { intents, spendingState, type SpendingIntent } from "./spending-search"
import { captureSide } from "../replays"
import { fightSummary } from "../engine"
import type { Scenario } from "../types"

/**
 * One featurizer serves both data capture and in-game scoring, so the fitted
 * placement model always sees exactly the inputs it was trained on.
 */
const names = Object.values(Pkm) as string[]
const nameIndex = new Map(names.map((name, index) => [name, index + 1]))
const traits = Object.values(Synergy) as Synergy[]
export const valueVocabulary = names.length + 1
export const unitWidth = 11
export const rivalWidth = 7
export const scalarWidth = 22 + 5 + traits.length

export type ValueState = { s: number[]; u: number[][]; sh: number[]; r: number[][] }
type Spending = ReturnType<typeof spendingState>

const cap = (value: number, limit = 1) => Math.max(-limit, Math.min(limit, value))

export function valueState(room: TrainingRoom, player: Player, spending: Spending = spendingState(room, player)): ValueState {
  const rule = room.state.specialGameRule
  const xp = player.experienceManager
  const units = [...player.board.values()]
  const copies = new Map<string, number>()
  for (const unit of units) copies.set(unit.name, (copies.get(unit.name) ?? 0) + 1)
  const field = units.filter(unit => unit.positionY > 0)
  const alive = [...room.state.players.values()].filter(other => other.alive)
  const rivals = alive.filter(other => other.id !== player.id).sort((a, b) => b.life - a.life)
  const capacity = getMaxTeamSize(xp.level, rule)
  const last = player.history.at(-1)?.result
  // The combat engine is an exact model, so the board's strength against this lobby is observed, not learned.
  const combat = [0, 0, 0, 0, 0]
  if (field.length) {
    const side = captureSide(player)
    const scenario: Scenario = {
      id: "value", label: "", stage: room.state.stageLevel, hp: player.life, gold: player.money, shop: [], xp: 0, freeRolls: 0,
      additions: [], player: side, opponent: side, original: "", weather: "", rule: rule || null, playerWasRed: false
    }
    const swings: number[] = []
    for (const [index, other] of rivals.entries()) {
      if (![...other.board.values()].some(unit => unit.positionY > 0)) continue
      try { swings.push(fightSummary(scenario, side, captureSide(other), room.state.stageLevel * 131 + index, index % 2 === 1).hpSwing) }
      catch { /* An unsupported board leaves this rival out of the estimate. */ }
    }
    if (swings.length) {
      combat[0] = 1
      combat[1] = swings.filter(swing => swing > 0).length / swings.length
      combat[2] = cap(swings.reduce((sum, swing) => sum + swing, 0) / swings.length / 20, 2)
      combat[3] = cap(Math.min(...swings) / 20, 2)
      combat[4] = cap(Math.max(...swings) / 20, 2)
    }
  }
  const s = [
    room.state.stageLevel / 35, player.life / 100, cap(player.money / 60, 2), xp.level / 9,
    cap(xp.experience / Math.max(1, xp.expNeeded)), cap(player.streak / 8), cap(player.shopFreeRolls / 5),
    alive.length / 8, (1 + rivals.filter(other => other.life > player.life).length) / 8,
    Number(last === "DEFEAT"), Number(last === "WIN"), Math.min(5, Math.floor(player.money / 10)) / 5,
    room.getTeamSize(player.board) / 9, capacity / 9, (units.length - field.length) / 8, cap(player.items.length / 10),
    cap(player.items.filter(item => !ItemComponents.includes(item)).length / 5),
    Number(spending.eligible), Number(spending.canLevel), Number(spending.canRoll), spending.features[5],
    cap(player.choices.length / 3), ...combat,
    ...traits.map(trait => cap((player.synergies.get(trait) ?? 0) / 9)),
  ]
  const u = units.map(unit => [
    nameIndex.get(unit.name) ?? 0, Number(unit.positionY > 0), unit.stars / 3, unit.positionY / 3, unit.positionX / 7,
    unit.items.size / 3, [...unit.items].filter(item => !ItemComponents.includes(item)).length / 3,
    cap(getBuyPrice(unit.name, rule) / 10, 3), cap(unit.maxHP / 1000, 3), cap(unit.atk / 50, 3), cap(unit.range / 4),
    cap((copies.get(unit.name) ?? 1) / 3, 3),
  ])
  const sh = [...player.shop].filter(name => name !== Pkm.DEFAULT).map(name => nameIndex.get(name) ?? 0)
  const r = rivals.map(other => {
    const board = [...other.board.values()].filter(unit => unit.positionY > 0)
    return [other.life / 100, other.experienceManager.level / 9, cap(board.reduce((sum, unit) => sum + unit.stars, 0) / 24, 2),
      board.length / 9, cap(board.reduce((sum, unit) => sum + unit.items.size, 0) / 20, 2), cap(other.streak / 8),
      cap((other.life - player.life) / 100)]
  })
  return { s, u, sh, r }
}

type Layer = { w: number[][]; b: number[] }
export type ValueModel = {
  version: 2; kind: "placement-value"; margin: number; vocabulary: number; scalarWidth: number; unitWidth: number; rivalWidth: number
  embedding: number[][]; unit: Layer; rival: Layer; trunk: Layer[]
  fixtures?: { state: ValueState; intent: number; expected: number }[]
}

function affine(layer: Layer, input: number[], relu = true) {
  return layer.w.map((row, index) => {
    let total = layer.b[index]
    for (let i = 0; i < row.length; i++) total += row[i] * input[i]
    return relu && total < 0 ? 0 : total
  })
}

function pooled(rows: number[][], width: number) {
  const mean = Array<number>(width).fill(0), peak = Array<number>(width).fill(0)
  if (!rows.length) return mean.concat(peak)
  peak.fill(-Infinity)
  for (const row of rows) for (let i = 0; i < width; i++) {
    mean[i] += row[i] / rows.length
    if (row[i] > peak[i]) peak[i] = row[i]
  }
  return mean.concat(peak)
}

/** Expected final placement (1 is best) if the seat takes this spending intent now and plays Craft afterwards. */
export function expectedPlacement(model: ValueModel, state: ValueState, intent: number) {
  const width = model.embedding[0].length
  const hidden = model.unit.b.length
  const encoded = state.u.map(unit => ({ field: unit[1] === 1,
    vector: affine(model.unit, model.embedding[unit[0]].concat(unit.slice(1))) }))
  const shop = Array<number>(width).fill(0)
  for (const name of state.sh) for (let i = 0; i < width; i++) shop[i] += model.embedding[name][i] / state.sh.length
  const rivals = state.r.map(rival => affine(model.rival, rival))
  let activation = [
    ...state.s,
    ...pooled(encoded.filter(unit => unit.field).map(unit => unit.vector), hidden),
    ...pooled(encoded.filter(unit => !unit.field).map(unit => unit.vector), hidden),
    ...shop, ...pooled(rivals, model.rival.b.length),
    ...intents.map((_, index) => Number(index === intent)),
  ]
  model.trunk.forEach((layer, index) => { activation = affine(layer, activation, index < model.trunk.length - 1) })
  const peak = Math.max(...activation)
  const weights = activation.map(logit => Math.exp(logit - peak))
  const total = weights.reduce((sum, weight) => sum + weight, 0)
  return weights.reduce((sum, weight, place) => sum + (place + 1) * weight / total, 0)
}

export function readValueModel(path: string): ValueModel {
  const model: ValueModel = JSON.parse(readFileSync(path, "utf8"))
  if (model.version !== 2 || model.kind !== "placement-value" || model.vocabulary !== valueVocabulary ||
      model.scalarWidth !== scalarWidth || model.unitWidth !== unitWidth || model.rivalWidth !== rivalWidth ||
      !Number.isFinite(model.margin) || model.margin < 0) {
    throw new Error("The placement value model does not match this featurizer.")
  }
  for (const fixture of model.fixtures ?? []) {
    const actual = expectedPlacement(model, fixture.state, fixture.intent)
    if (Math.abs(actual - fixture.expected) > 1e-3) {
      throw new Error("The placement value model disagrees with its exported fixtures (" + actual + " vs " + fixture.expected + ").")
    }
  }
  return model
}

/** One step of policy improvement over Craft: take the intent with the best predicted placement. */
export function chooseValueSpending(model: ValueModel, room: TrainingRoom, player: Player, spending: Spending) {
  if (!spending.eligible) return { intent: "craft" as SpendingIntent, gain: 0 }
  const state = valueState(room, player, spending)
  const baseline = expectedPlacement(model, state, 0)
  let intent: SpendingIntent = "craft"
  let best = baseline - model.margin
  for (const [index, option] of intents.entries()) {
    if (index === 0 || option === "level" && !spending.canLevel || option === "roll" && !spending.canRoll) continue
    const predicted = expectedPlacement(model, state, index)
    if (predicted < best) {
      best = predicted
      intent = option
    }
  }
  return { intent, gain: intent === "craft" ? 0 : baseline - best }
}
