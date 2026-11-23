import assert from "node:assert/strict"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type GameState from "../.full-upstream/app/rooms/states/game-state"
import { selectMatchups } from "../.full-upstream/app/core/matchmaking"
import { seededRandom } from "../engine"
import { forecastOpponents } from "./matchup-forecast"

const original = Math.random
try {
  Math.random = seededRandom(7619)
  for (const count of [2, 3, 5, 8]) {
    const players = Array.from({ length: count }, (_, index) => ({
      id: String(index), alive: true, opponents: new Map(), history: []
    })) as unknown as Player[]
    const state = { players: new Map(players.map(player => [player.id, player])) } as unknown as GameState
    for (let round = 0; round < 3; round++) {
      const predicted = forecastOpponents(players)
      const frequencies = new Map<string, number>()
      const observations = 650
      const note = (self: string, other: string, ghost: boolean) => {
        const key = [self, other, ghost].join("/")
        frequencies.set(key, (frequencies.get(key) ?? 0) + 1)
      }
      for (let sample = 0; sample < observations; sample++) {
        for (const { bluePlayer, redPlayer, ghost } of selectMatchups(state)) {
          note(bluePlayer.id, redPlayer.id, !!ghost)
          if (!ghost) note(redPlayer.id, bluePlayer.id, false)
        }
      }
      for (const player of players) {
        const distribution = predicted.get(player.id)!
        assert(Math.abs(distribution.reduce((sum, item) => sum + item.probability, 0) - 1) < 1e-10)
        const seen = new Set(distribution.map(item => [player.id, item.player.id, item.ghost].join("/")))
        for (const [key, occurrences] of frequencies) {
          if (key.startsWith(player.id + "/")) assert(seen.has(key), "Unexpected native pairing " + key)
        }
        for (const option of distribution) {
          const key = [player.id, option.player.id, option.ghost].join("/")
          const actual = (frequencies.get(key) ?? 0) / observations
          assert(Math.abs(actual - option.probability) < 0.085, "Frequency mismatch " + key)
        }
      }
      for (const { bluePlayer, redPlayer, ghost } of selectMatchups(state)) {
        const sides = ghost ? [[bluePlayer, redPlayer]] : [[bluePlayer, redPlayer], [redPlayer, bluePlayer]]
        for (const [self, enemy] of sides) {
          self.opponents.set(enemy.id, (self.opponents.get(enemy.id) ?? 0) + 1)
          self.history.push({ id: ghost ? "ghost-" + enemy.id : enemy.id } as Player["history"][number])
        }
      }
    }
  }
  console.log("Forecast matches native pairing support and frequencies for two, three, five and eight seats.")
} finally {
  Math.random = original
}
