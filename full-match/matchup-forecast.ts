import { getDistance } from "../.full-upstream/app/core/matchmaking"
import type Player from "../.full-upstream/app/models/colyseus-models/player"

type Edge = { first: Player; second: Player; ghost: boolean; count: number; distance: number }
export type OpponentForecast = { player: Player; ghost: boolean; probability: number }

/** Enumerate the equally weighted optimal matchings using public matchup history. */
export function forecastOpponents(players: readonly Player[]): Map<string, OpponentForecast[]> {
  const standings = new Map<string, Map<string, OpponentForecast>>()
  if (players.length <= 1) return new Map()
  const histories = new Map(players.map(player => {
    const encounters = new Map<string, number>()
    for (const item of player.history) {
      const id = item.id.replace(/^ghost-/, "")
      encounters.set(id, (encounters.get(id) ?? 0) + 1)
    }
    return [player, encounters]
  }))
  const edge = (first: Player, second: Player, ghost: boolean): Edge => ({
    first, second, ghost,
    count: (histories.get(first)!.get(second.id) ?? 0) + (ghost ? 0 : histories.get(second)!.get(first.id) ?? 0),
    distance: getDistance(first, second, ghost)
  })
  const real = new Map(players.map(first => [first, new Map(players.filter(second => second !== first)
    .map(second => [second, edge(first, second, false)]))]))
  let bestCount = Infinity
  let bestDistance = -Infinity
  let combinations = 0
  const add = (first: Player, second: Player, ghost: boolean) => {
    const options = standings.get(first.id) ?? new Map<string, OpponentForecast>()
    const key = (ghost ? "ghost/" : "real/") + second.id
    const option = options.get(key) ?? { player: second, ghost, probability: 0 }
    option.probability++
    options.set(key, option)
    standings.set(first.id, options)
  }
  const visit = (remaining: readonly Player[], edges: Edge[], count: number, distance: number) => {
    if (count > bestCount) return
    if (!remaining.length) {
      if (count === bestCount && distance < bestDistance) return
      if (count < bestCount || distance > bestDistance) {
        bestCount = count
        bestDistance = distance
        combinations = 0
        standings.clear()
      }
      combinations++
      for (const { first, second, ghost } of edges) {
        add(first, second, ghost)
        if (!ghost) add(second, first, false)
      }
      return
    }
    const [first, ...others] = remaining
    for (const second of others) {
      const pair = real.get(first)!.get(second)!
      visit(others.filter(player => player !== second), [...edges, pair], count + pair.count, distance + pair.distance)
    }
  }
  // Native matchmaking enumerates every order of the disjoint real pairs.
  // The multiplicity is constant, so the canonical matchings have equal weight.
  if (players.length % 2 === 0) visit(players, [], 0, 0)
  else for (const first of players) {
    const others = players.filter(player => player !== first)
    for (const second of others) {
      const pair = edge(first, second, true)
      visit(others, [pair], pair.count, pair.distance)
    }
  }
  return new Map([...standings].map(([id, options]) => [id, [...options.values()]
    .map(option => ({ ...option, probability: option.probability / combinations }))
    .sort((a, b) => b.probability - a.probability)]))
}
