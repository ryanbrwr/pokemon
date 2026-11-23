import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { readFileSync } from "node:fs"

const family = (name: Pkm) => PkmFamily[name] ?? name
// The independent high-rank holdout starts at 1450.
type Example = { families: Set<Pkm>; items: Map<Pkm, Set<string>> }
let examples: Example[] | undefined
function loadExamples(): Example[] {
  const file = "full-match/benchmark/elite-coach-lineups.json"
  const history: { elo: number; place: number; units: { name: string; items: string[] }[] }[] = JSON.parse(readFileSync(file, "utf8"))
  return history.filter(record => record.elo < 1450 && record.place <= 4).map(record => ({
    families: new Set(record.units.map(unit => family(unit.name as Pkm))),
    items: new Map(record.units.map(unit => [family(unit.name as Pkm), new Set(unit.items)]))
  }))
}

export function eliteArchetype(stage: number, board: Pokemon[]) {
  if (stage < 12) return undefined
  const field = new Set(board.filter(unit => unit.positionY > 0 && unit.doesCountForTeamSize).map(unit => family(unit.name)))
  const bench = new Set(board.filter(unit => unit.positionY === 0 && unit.canBePlaced).map(unit => family(unit.name)))
  examples ??= loadExamples()
  const compatible = examples.flatMap(example => {
    let matches = 0
    let score = 0
    for (const kind of example.families) {
      if (field.has(kind)) { matches++; score += 3 }
      else if (bench.has(kind)) score++
    }
    if (matches < 3) return []
    const itemOverlap = board.filter(unit => unit.positionY > 0).reduce((sum, unit) => {
      const seen = example.items.get(family(unit.name))
      return sum + [...unit.items].filter(item => seen?.has(item)).length
    }, 0)
    return [{ example, score: score + itemOverlap * 0.5 }]
  }).sort((a, b) => b.score - a.score).slice(0, 3)
  if (!compatible.length) return undefined
  return {
    candidate(name: Pkm) {
      return compatible.reduce((votes, { example }) => votes + Number(example.families.has(family(name))), 0)
    },
    holder(name: Pkm, item: Item) {
      return compatible.reduce((votes, { example }) => votes + Number(!!example.items.get(family(name))?.has(item)), 0)
    }
  }
}
