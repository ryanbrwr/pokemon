import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import fitted from "./benchmark/board-model-1.json"

/**
 * The fitted board model (board-model.py): a score for a whole fielded board at a stage, in the units of the measured
 * fight result against real boards. The difference between two boards' scores is the predicted effect of the edit
 * between them. Plain arithmetic on stored weights, so it runs inside the simulator with nothing else installed.
 */
export type Piece = { name: string; stars?: number; x: number; y: number; items: readonly string[] }
type Layer = [number[][], number[]]
const model = fitted as unknown as {
  width: number; scale: number; names: Record<string, number>; items: Record<string, number>; types: string[]
  unit: number[][]; star: number[][]; place: number[][]; item: number[][]; stage: number[][]
  traits: Layer; body: Layer[]; head: Layer[]
}
const width = model.width
const typeIndex = new Map(model.types.map((type, index) => [type, index]))

function linear([weights, bias]: Layer, input: Float64Array) {
  const output = new Float64Array(weights.length)
  for (let row = 0; row < weights.length; row++) {
    const line = weights[row]
    let total = bias[row]
    for (let column = 0; column < line.length; column++) total += line[column] * input[column]
    output[row] = total
  }
  return output
}

// The exact GELU through an error-function approximation accurate to about 1e-7.
function gelu(values: Float64Array) {
  for (let index = 0; index < values.length; index++) {
    const x = values[index], z = Math.abs(x) / Math.SQRT2, t = 1 / (1 + 0.3275911 * z)
    const erf = 1 - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-z * z)
    values[index] = 0.5 * x * (1 + (x < 0 ? -erf : erf))
  }
  return values
}

/** Whether every unit is one the model was fitted on. */
export function boardKnown(units: readonly Piece[]) {
  return units.length > 0 && units.length <= 12 && units.every(unit => model.names[unit.name] !== undefined)
}

export function boardValue(units: readonly Piece[], stage: number) {
  const traits = new Float64Array(model.types.length)
  const seen = new Set<string>()
  for (const unit of units) {
    const family = PkmFamily[unit.name as Pkm]
    for (const type of getPokemonData(unit.name as Pkm).types) {
      const index = typeIndex.get(type)
      if (index === undefined || seen.has(type + family)) continue
      seen.add(type + family)
      traits[index]++
    }
  }
  const context = linear(model.traits, traits)
  const stageRow = model.stage[Math.min(stage, 39)]
  for (let index = 0; index < width; index++) context[index] += stageRow[index]
  const pooled = new Float64Array(2 * width)
  for (const unit of units) {
    let token = new Float64Array(width)
    const rows = [model.unit[model.names[unit.name]], model.star[Math.min(unit.stars ?? 1, 4)], model.place[1 + unit.x + 8 * (unit.y - 1)],
      ...unit.items.slice(0, 4).map(item => model.item[model.items[item] ?? 0])]
    for (const row of rows) for (let index = 0; index < width; index++) token[index] += row[index]
    for (let index = 0; index < width; index++) token[index] += context[index]
    for (const layer of model.body) token = gelu(linear(layer, token))
    for (let index = 0; index < width; index++) pooled[index] += token[index] / units.length
  }
  pooled.set(context, width)
  return linear(model.head[1], gelu(linear(model.head[0], pooled)))[0] * model.scale
}
