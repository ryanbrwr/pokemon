import { readFileSync, renameSync, writeFileSync } from "node:fs"
import { randomUUID } from "node:crypto"
import { resolve } from "node:path"
import type { Correction } from "./mistakes"
import { EloEngine } from "../.full-upstream/app/core/elo-engine"

export const TARGET_ELO = 1150
const ratingFile = resolve(process.env.PAC_FULL_RATING_FILE || ".training-rating.json")
type Result = { id: string; place: number; change: number; rating: number; corrections?: Correction[] }
type Rating = { rating: number; games: number; last: Result | null; settled: string[]; recent?: Result[] }

export function readRating(): Rating {
  try {
    const rating = JSON.parse(readFileSync(ratingFile, "utf8"))
    if (Number.isFinite(rating.rating) && Number.isInteger(rating.games) && Array.isArray(rating.settled)) return rating
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error
  }
  return { rating: TARGET_ELO, games: 0, last: null, settled: [] }
}

export function publicRating() {
  const { rating, games, last, recent = [] } = readRating()
  return { rating, games, last, recent, provisional: games < 10, opponentTarget: TARGET_ELO, trainingTarget: 10 }
}

export function recordResult(id: string, place: number, opponentRatings: number[], corrections: Correction[] = []) {
  if (!Number.isInteger(place) || place < 1 || place > 8 || opponentRatings.length !== 7) {
    throw new Error("A rating result needs a completed placement against seven opponents.")
  }
  const current = readRating()
  if (current.settled.includes(id)) return current.last?.id === id ? current.last : null
  const engine = new EloEngine()
  // Pairwise Elo from average finish score and the distribution of opponent strengths.
  // Some opponents are still alive when the human is eliminated, but the count beaten is known.
  const expected = opponentRatings.reduce((sum, elo) => sum + engine.getExpected(current.rating, elo), 0) / 7
  const actual = (8 - place) / 7
  const unbounded = Math.round(32 * (actual - expected))
  const rating = Math.max(0, current.rating + unbounded)
  const result = { id, place, change: rating - current.rating, rating, corrections: corrections.slice(0, 24) }
  const next = {
    rating, games: current.games + 1, last: result, recent: [...(current.recent ?? []).slice(-9), result], settled: [...current.settled.slice(-99), id]
  }
  const temporary = ratingFile + "." + randomUUID() + ".tmp"
  writeFileSync(temporary, JSON.stringify(next) + "\n", { mode: 0o600 })
  renameSync(temporary, ratingFile)
  return result
}
