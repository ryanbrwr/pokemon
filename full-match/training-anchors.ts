import { readFileSync } from "node:fs"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { fight } from "../engine"
import type { Scenario, Side } from "../types"

type RecordLineup = { elo: number; units: { name: string; items: string[] }[] }
export const anchorStages = [{ stage: 20, weight: 1 }, { stage: 24, weight: 2 }, { stage: 28, weight: 3 }]
export const anchorWeightTotal = anchorStages.reduce((total, entry) => total + entry.weight, 0)
const columns = [3, 4, 2, 5, 1, 6, 0, 7]

function key(record: RecordLineup) {
  return record.units.map(unit => unit.name + "/" + [...unit.items].sort().join(",")).sort().join(";")
}

export function loadTrainingAnchors(): Side[] {
  const records: RecordLineup[] = JSON.parse(readFileSync(
    "full-match/benchmark/elite-coach-lineups.json", "utf8"))
  const excluded = new Set(records.filter(record => record.elo >= 1450).map(key))
  const seen = new Set<string>()
  const result: Side[] = []
  for (const record of records) {
    if (record.elo < 1400 || record.elo >= 1450 || record.units.length < 5 || record.units.length > 10 ||
      record.units.some(unit => !Object.hasOwn(Pkm, unit.name) || unit.items.some(item => !Object.hasOwn(Item, item)))) continue
    const signature = key(record)
    if (excluded.has(signature) || seen.has(signature)) continue
    seen.add(signature)
    const ordered = record.units.map(unit => {
      const model = PokemonFactory.createPokemonFromName(unit.name as Pkm)
      return { ...unit, model }
    }).sort((a, b) => b.model.maxHP - a.model.maxHP)
    const count = [0, 0, 0, 0]
    const units = ordered.map(({ name, items, model }, index) => {
      const row = model.range <= 1 ? 3 : 1
      const offset = count[row]++
      return { id: String(index), name, items, stars: model.stars,
        x: columns[offset % columns.length], y: offset < columns.length ? row : 2 }
    })
    result.push({ name: "Training anchor " + (result.length + 1), elo: record.elo, units, items: [], level: units.length })
  }
  if (result.length < 2) throw new Error("Need two distinct 1400–1449 training anchors")
  return result
}

export function scoreAgainstTrainingAnchors(anchors: Side[], player: Side, stage: number, seed: number, rule: string | null) {
  const offset = (Math.imul(seed, 17) + stage * 31) >>> 0
  const start = offset % anchors.length
  const stride = 1 + (offset >>> 8) % (anchors.length - 1)
  let score = 0
  for (const [index, opponent] of [anchors[start], anchors[(start + stride) % anchors.length]].entries()) {
    const scenario: Scenario = { id: "training-anchor", label: "", stage, hp: 100, gold: 0,
      shop: [], xp: 0, freeRolls: 0, additions: [], player, opponent, original: "", weather: "", rule, playerWasRed: false }
    const outcome = fight(scenario, player, opponent, seed ^ (stage * 797 + index * 1337), index === 1)
    const survivors = Math.min(1, outcome.remaining[1] / opponent.units.length)
    score += outcome.outcome === "win" ? 1 : outcome.outcome === "draw" ? 0.5 : (1 - survivors) * 0.4
  }
  return score / 2
}
