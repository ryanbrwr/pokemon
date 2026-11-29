import type { Option } from "./reinforcement"

type SearchTape = {
  checkpointHash: string
  rootHash: string
  stage: number
  state: number[]
  options: Option[]
  placements: number[][]
  criticInput?: number[]
  baselineOption?: number
}

export type SearchTrainingExample = SearchTape & (
  { version: 1 } | { version: 2; evaluatedIndices: number[]; futureSeeds: number[]; futureMode?: "sequential" | "phase-aligned" }
)

export function evaluatedOptions(example: SearchTrainingExample) {
  if ((example.version !== 1 && example.version !== 2) ||
      !Array.isArray(example.options) || !Array.isArray(example.placements) || example.placements.length < 2 ||
      example.placements.some(places => !Array.isArray(places) || places.length < 2 ||
        places.length !== example.placements[0].length ||
        places.some(place => !Number.isInteger(place) || place < 1 || place > 8))) {
    return undefined
  }
  if (example.version === 1) {
    return example.options.length === example.placements.length ? example.options.map((_, index) => index) : undefined
  }
  const indices = example.evaluatedIndices
  if (!Array.isArray(indices) || indices.length !== example.placements.length ||
      new Set(indices).size !== indices.length ||
      indices.some(index => !Number.isInteger(index) || index < 0 || index >= example.options.length) ||
      !Array.isArray(example.futureSeeds) || example.futureSeeds.length !== example.placements[0].length ||
      new Set(example.futureSeeds).size !== example.futureSeeds.length ||
      example.futureSeeds.some(seed => !Number.isSafeInteger(seed))) {
    return undefined
  }
  return indices
}

function evaluatedMass(priors: number[], indices: number[]) {
  const mass = indices.reduce((total, index) => total + priors[index], 0)
  if (!Number.isFinite(mass) || mass <= 0) throw new Error("Evaluated actions need positive native probability mass.")
  return mass
}

export function fullMenuPreferenceTarget(priors: number[], indices: number[], placements: number[][], baseline: number,
  requireFutureAgreement = false) {
  const reference = placements[indices.indexOf(baseline)]
  const totalPrior = evaluatedMass(priors, indices)
  const gains = placements.map((places, index) => {
    if (indices[index] === baseline) return 0
    const differences = places.map((place, future) => reference[future] - place)
    if (requireFutureAgreement) {
      const middle = Math.floor(differences.length / 2)
      const first = differences.slice(0, middle).reduce((total, gain) => total + gain, 0)
      const second = differences.slice(middle).reduce((total, gain) => total + gain, 0)
      if (first * second <= 0) return 0
    }
    const mean = differences.reduce((total, gain) => total + gain, 0) / differences.length
    const variance = differences.reduce((total, gain) => total + (gain - mean) ** 2, 0) /
      (differences.length * (differences.length - 1))
    return mean / Math.sqrt(.25 + variance)
  })
  const target = priors.slice()
  if (gains.every(gain => gain === 0)) return target
  // Matched returns identify preferences within the evaluated actions only.
  const weights = indices.map((index, branch) => priors[index] * Math.exp(gains[branch]))
  const totalWeight = weights.reduce((total, weight) => total + weight, 0)
  for (const [branch, index] of indices.entries()) {
    target[index] = totalPrior * (weights[branch] / totalWeight)
  }
  return target
}

export function evaluatedPreferenceGain(before: number[], after: number[], indices: number[], placements: number[][]) {
  const baselineEvaluatedMass = evaluatedMass(before, indices)
  const fittedEvaluatedMass = evaluatedMass(after, indices)
  const conditionalGain = indices.reduce((total, index, branch) => {
    const meanPlace = placements[branch].reduce((sum, place) => sum + place, 0) / placements[branch].length
    return total + (before[index] / baselineEvaluatedMass - after[index] / fittedEvaluatedMass) * meanPlace
  }, 0)
  return { conditionalGain, baselineEvaluatedMass, fittedEvaluatedMass,
    evaluatedMassShift: fittedEvaluatedMass - baselineEvaluatedMass,
    fixedMassPlacementGain: baselineEvaluatedMass * conditionalGain }
}

function rankedTargetProbabilities(priors: number[], options: Option[]) {
  const byKind = new Map<Option["kind"], number[]>()
  for (const [index, option] of options.entries()) {
    const members = byKind.get(option.kind) ?? []
    members.push(index)
    byKind.set(option.kind, members)
  }
  const ranked = priors.map(() => 0)
  for (const members of byKind.values()) {
    const first = members.reduce((best, index) => priors[index] > priors[best] ? index : best)
    // A sampled, tied maximum remains selected. Other draws choose the first maximum in native order.
    for (const index of members) ranked[priors[index] === priors[first] ? index : first] += priors[index]
  }
  return ranked
}

export function rankedPreferenceBounds(before: number[], after: number[], options: Option[], indices: number[], placements: number[][]) {
  const means = new Map(indices.map((index, branch) => [
    index, placements[branch].reduce((a, b) => a + b, 0) / placements[branch].length,
  ]))
  const original = rankedTargetProbabilities(before, options)
  const fitted = rankedTargetProbabilities(after, options)
  let low = 0, high = 0, observedMassBefore = 0, observedMassAfter = 0
  for (const [index, oldMass] of original.entries()) {
    const delta = oldMass - fitted[index]
    const mean = means.get(index)
    if (mean !== undefined) {
      low += delta * mean
      high += delta * mean
      observedMassBefore += oldMass
      observedMassAfter += fitted[index]
    } else {
      // An unevaluated target can finish anywhere from first through eighth.
      low += Math.min(delta, 8 * delta)
      high += Math.max(delta, 8 * delta)
    }
  }
  return { low, high, observedMassBefore, observedMassAfter }
}
