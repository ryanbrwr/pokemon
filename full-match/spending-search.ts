import { readFileSync } from "node:fs"
import { ExpTable } from "../.full-upstream/app/config"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { type CountEvolutionRule, EvolutionType } from "../.full-upstream/app/types/EvolutionRules"
import type { TrainingRoom } from "./room"

export const intents = ["craft", "bank", "level", "roll"] as const
export type SpendingIntent = typeof intents[number]
type Intervention = Exclude<SpendingIntent, "craft">
export type SpendingBook = { version: 1; margin: number; coefficients: Record<Intervention, number[]> }
const featureCount = 12

export function spendingState(room: TrainingRoom, player: Player) {
  const stage = room.state.stageLevel
  const rule = room.state.specialGameRule
  const xp = player.experienceManager
  const cost = Math.ceil(((ExpTable[xp.level] ?? xp.experience) - xp.experience) / 4) * getLevelUpCost(rule)
  const units = [...player.board.values()].filter(unit => unit.canBePlaced && unit.doesCountForTeamSize)
  const field = units.filter(unit => unit.positionY > 0)
  const bench = units.filter(unit => unit.positionY === 0)
  const roomOnLevel = xp.canLevelUp() && getMaxTeamSize(xp.level + 1, rule) > getMaxTeamSize(xp.level, rule)
  const canLevel = xp.canLevelUp() && roomOnLevel && cost > 0 && player.money >= cost + 2 &&
    units.length > room.getTeamSize(player.board) && field.length >= getMaxTeamSize(xp.level, rule)
  const pairs = new Set(field.filter(unit => unit.evolutionRule.type === EvolutionType.COUNT &&
    units.filter(copy => copy.name === unit.name).length >= (unit.evolutionRule as CountEvolutionRule).numberRequired - 1).map(unit => unit.name))
  const canRoll = player.money >= 5 || player.shopFreeRolls > 0
  const features = [1, stage / 35, player.life / 100, Math.min(1.5, player.money / 60), xp.level / 9,
    Math.min(1, cost / 60), bench.length / 8, Math.max(0, ...bench.map(unit => unit.stars)) / 3,
    Math.min(1, pairs.size / 4), field.reduce((sum, unit) => sum + unit.stars, 0) / 24,
    Number(player.history.at(-1)?.result === "DEFEAT"), Number(canLevel)]
  return { features, canLevel, canRoll, eligible: stage >= 12 && stage <= 28 && !(stage in PVEStages) && field.length >= 4 }
}

export function readSpendingBook(path: string): SpendingBook {
  const book: SpendingBook = JSON.parse(readFileSync(path, "utf8"))
  if (book.version !== 1 || !Number.isFinite(book.margin) || book.margin < 0 ||
      intents.slice(1).some(intent => {
        const weights = book.coefficients?.[intent as Intervention]
        return !Array.isArray(weights) || weights.length !== featureCount || !weights.every(Number.isFinite)
      })) throw new Error("Invalid spending search evaluator.")
  return book
}

export function chooseSpending(book: SpendingBook, state: ReturnType<typeof spendingState>): SpendingIntent {
  if (!state.eligible) return "craft"
  let choice: SpendingIntent = "craft"
  let best = book.margin
  for (const intent of ["bank", "level", "roll"] as const) {
    if (intent === "level" && !state.canLevel || intent === "roll" && !state.canRoll) continue
    const value = state.features.reduce((total, feature, i) => total + feature * book.coefficients[intent][i], 0)
    if (value > best) {
      best = value
      choice = intent
    }
  }
  return choice
}
