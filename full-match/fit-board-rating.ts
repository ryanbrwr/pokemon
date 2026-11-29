import { runNativeTrainer } from "./native-train"
import { readFileSync, writeFileSync } from "node:fs"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Item, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { fight } from "../engine"
import type { Scenario, Side } from "../types"
import { boardFeatures, boardFeatureNames as names } from "./board-rating"
import { loadTrainingAnchors } from "./training-anchors"

type Capture = { seed: number; boards: [number, Side[]][] }
type Observation = { seed: number; difference: number[]; outcome: number }
const templates = new Map<Pkm, ReturnType<typeof PokemonFactory.createPokemonFromName>>()
function template(name: Pkm) {
  const existing = templates.get(name)
  if (existing) return existing
  const created = PokemonFactory.createPokemonFromName(name)
  templates.set(name, created)
  return created
}
function features(side: Side) {
  const families = new Map<Pkm, Set<Synergy>>()
  const counts = new Map(side.bonuses as [Synergy, number][] | undefined)
  const team = [] as ReturnType<typeof PokemonFactory.createPokemonFromName>[]
  for (const unit of side.units) {
    if (unit.y === 0) continue
    const name = unit.name as Pkm
    const existing = template(name)
    const model = PokemonFactory.createPokemonFromName(name)
    if (unit.stats) Object.assign(model, unit.stats)
    model.stars = unit.stars ?? existing.stars
    for (const item of unit.items as Item[]) model.items.add(item)
    team.push(model)
    const family = PkmFamily[name] ?? name
    const traits = families.get(family) ?? new Set<Synergy>()
    for (const trait of unit.types ?? [...existing.types]) traits.add(trait as Synergy)
    for (const item of unit.items) {
      const trait = (SynergyGivenByItem as Partial<Record<string, Synergy>>)[item]
      if (trait) traits.add(trait)
    }
    families.set(family, traits)
  }
  for (const traits of families.values()) for (const trait of traits) counts.set(trait, (counts.get(trait) ?? 0) + 1)
  return boardFeatures(team, counts)
}
const probability = (weights: number[], values: number[]) =>
  1 / (1 + Math.exp(-weights.reduce((sum, weight, index) => sum + weight * values[index], 0)))
function fit(rows: Observation[], penalty: number, indexSubset = names.map((_, index) => index)) {
  const weights = names.map(() => 0)
  for (let epoch = 0; epoch < 250; epoch++) {
    const sums = names.map(() => 0)
    for (const row of rows) {
      const residual = probability(weights, row.difference) - row.outcome
      for (const index of indexSubset) sums[index] += residual * row.difference[index]
    }
    for (const index of indexSubset) weights[index] -= 0.08 * (sums[index] / rows.length + penalty * weights[index])
  }
  return weights
}
const score = (weights: number[], rows: Observation[]) => {
  let sum = 0, correct = 0
  for (const row of rows) {
    const p = Math.max(1e-7, Math.min(1 - 1e-7, probability(weights, row.difference)))
    sum -= row.outcome * Math.log(p) + (1 - row.outcome) * Math.log(1 - p)
    correct += row.outcome === 0.5 ? 0.5 : Number((p > 0.5) === (row.outcome > 0.5))
  }
  return { logLoss: sum / rows.length, accuracy: correct / rows.length, bouts: rows.length }
}
if (process.env.PAC_TRAIN_REFERENCE !== "1") {
  runNativeTrainer("--fit-board-rating", process.argv.slice(2))
  process.exit(process.exitCode ?? 0)
}
const counterfactual = process.argv.includes("--counterfactual")
const [output, ...files] = process.argv.slice(2).filter(arg => arg !== "--counterfactual")
if (files.length < 4) throw new Error("Usage: fit-board-rating.ts OUTPUT.json four or more capture files")
const captures: Capture[] = files.map(file => JSON.parse(readFileSync(file, "utf8")))
const anchors = loadTrainingAnchors()
const seen = new Set<number>()
const rows: Observation[] = []
for (const { seed, boards } of captures) {
  seen.add(seed)
  for (const [stage, sides] of boards) {
    for (const [i, player] of sides.entries()) {
      const comparisons = [
        ...Array.from({ length: Math.min(9, anchors.length) }, (_, index) => anchors[(index + i + seed) % anchors.length]),
        ...sides.slice(i + 1)
      ]
      const a = features(player)
      if (counterfactual) {
        const moves = player.units.filter(unit => unit.y === 0 && unit.items.length === 0 &&
          template(unit.name as Pkm).canBePlaced && template(unit.name as Pkm).doesCountForTeamSize).flatMap(entering =>
          player.units.filter(unit => unit.y > 0 && unit.items.length === 0 &&
            template(unit.name as Pkm).canBeBenched && template(unit.name as Pkm).doesCountForTeamSize).map(outgoing => {
            const switched = { ...player, units: player.units.map(unit =>
              unit === entering ? { ...unit, x: outgoing.x, y: outgoing.y } :
              unit === outgoing ? { ...unit, x: entering.x, y: 0 } : unit) }
            const difference = features(switched).map((value, col) => value - a[col])
            return { switched, difference }
          }))
        moves.sort((left, right) => right.difference[1] - left.difference[1])
        const strides = [...new Set([0, Math.floor(moves.length / 3), Math.floor(moves.length * 2 / 3), moves.length - 1])]
        const selected = strides.flatMap(index => moves[index] ? [moves[index]] : [])
        for (const [index, opponent] of [...sides.filter(side => side !== player).slice(0, 2), comparisons[0]].entries()) {
          const scenario: Scenario = { id: "fit-legal-swap", label: "", stage, hp: 100, gold: 0, shop: [], xp: 0, freeRolls: 0,
            additions: [], player, opponent, original: "", weather: "", rule: null, playerWasRed: false }
          const roll = (seed + stage * 29 + i * 67 + index * 139) | 0
          for (const red of [true, false]) {
            const baseline = fight(scenario, player, opponent, roll, red).hpSwing
            for (const { switched, difference } of selected) {
              const gain = fight(scenario, switched, opponent, roll, red).hpSwing - baseline
              rows.push({ seed, difference, outcome: gain > 0 ? 1 : gain < 0 ? 0 : 0.5 })
            }
          }
        }
        continue
      }
      for (const [index, opponent] of comparisons.entries()) {
        const b = features(opponent)
        const difference = a.map((value, col) => value - b[col])
        const scenario: Scenario = { id: "fit-board-rating", label: "", stage, hp: 100, gold: 0, shop: [], xp: 0, freeRolls: 0,
          additions: [], player, opponent, original: "", weather: "", rule: null, playerWasRed: false }
        for (const red of [true, false]) {
          const { outcome } = fight(scenario, player, opponent, (seed + stage * 29 + i * 67 + index * 139) | 0, red)
          rows.push({ seed, difference, outcome: outcome === "win" ? 1 : outcome === "loss" ? 0 : 0.5 })
        }
      }
    }
  }
}
if (seen.size < 4) throw new Error("Need at least four distinct lobby seeds")
const penalty = 0.04
const folds = [...seen].map(seed => {
  const train = rows.filter(row => row.seed !== seed)
  const test = rows.filter(row => row.seed === seed)
  return { seed, reference: score(fit(train, penalty, [0, 1, 2]), test), model: score(fit(train, penalty), test) }
})
const fitAll = fit(rows, penalty)
const weights = Object.fromEntries(names.map((name, index) => [name, fitAll[index]]))
const target = counterfactual ? "Change in HP swing after a legal empty-item bench swap." : "Winner of a native combat matchup."
writeFileSync(output, JSON.stringify({ method: "Leave one capture lobby seed out. No 1450+ benchmark lineups are used.", target,
  rows: rows.length, folds, weights }, null, 2) + "\n")

