import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import type { Learner, Option } from "./reinforcement"

export type BareLearner = Omit<Learner, "optionResidual" | "optionReadout" | "moveVisitReadout" | "earlyMarket">
type Parameters = Record<string, number[] | number[][]>
type FixedHead = { parameters: Parameters }
type LegacyHead = FixedHead & { sourceSha256: string }
type Fingerprint = { sourceSha256: string; contentSha256: string }
type HeadManifest = Fingerprint & { referenceSha256: string; fitStageRange: readonly [number, number] }
type ResidualManifest = { schemaSha256: string; reference: Fingerprint; early: HeadManifest; late: HeadManifest }
export type FrozenOptionResidual =
  | { version: 1; reference: BareLearner; early: LegacyHead; late: LegacyHead }
  | { version: 2; reference: BareLearner; early: FixedHead; late: FixedHead;
      manifest: ResidualManifest; manifestSha256: string }

// File digests verify the training artifacts at packaging time. The content digests
// verify the original numeric weights after the learner has been saved again.
const referenceFile = "0e782fe8616e107085ea80e904fdd5b182f305a0ad2a1c2891e3f296c755be89"
const referenceContent = "df70f54b4a198219a5dca710e0329407f1b3b04e8d97f7e8db33701095ea80b5"
const releases = {
  early: {
    file: "f1e3cca1fd82cbcd2aa59f107c6b4500b74e4cdbd17e723332e22318e2e4ddf2",
    content: "7cdb72eb4f3995261a6d0ddb1f4f6e24f5a59c23a2a0b5e26300cde89fe9469a",
    stages: [1, 13],
  },
  late: {
    file: "8b26145125112694e1e9c22e4f67a2b80e3a12630d5efed274955d9f53a5d257",
    content: "2a3cd58c4e9b059d34846ea4663657edf7b60b199b6c0e10c9fbe247e6bbf546",
    stages: [14, 26],
  },
} as const
const optionKinds = ["advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip", "combine", "town",
  "lock", "remove", "berry", "catch", "switch", "steer"] as const
const architecture = "wave82-factorized-option-residual"
const inputSchema = {
  stateSize: 39,
  stateOrder: ["native state[0:18]", "native criticInput[0:20] with zeros for missing entries", "native stage / 30"],
  stateNormalization: "Keep native vectors unchanged except for the stage scalar. No dataset statistics.",
  optionSize: 51,
  optionOrder: ["details[0:24]", "entities[0:16]", "lateBoardEffects[0:6]", "bias ?? 0", "kindBias ?? 0",
    "(moveIntent ?? -1) / 6", "Number(moveIntent is defined)", "min(1, token count / 4)"],
  optionNormalization: "Keep native values unchanged. Pad missing array elements to their declared widths with zeros.",
  tokenOrder: ["first 4 native token IDs + 1. Pad to 4 with zero."],
  tokenTableRows: 514,
  kindEvidenceOrder: ["log(1 + legal options of kind) / 6", "per-kind legal-option maxima over details[0:24]",
    "per-kind legal-option minima over details[0:24]"],
  kindEvidenceSize: 49,
}
const networkSchema = {
  parameterLayout: "Linear weight arrays are [output][input]. Bias arrays are [output].",
  kindEmbedding: 12,
  kindJointHiddenSize: 64,
  stateProjectionSize: 32,
  actionProjectionSize: 32,
  targetJointHiddenSize: 64,
  activation: "SiLU(x) = x / (1 + exp(-x))",
  targetProjectionOrder: ["a = action_proj(option)", "q = state_proj(state)", "a*q elementwise", "kind_embed[kind]"],
}
const parameterShapes = {
  kind_evidence: [16, 49], option_linear: [16, 51], option_cross: [16, 16], kind_scale: [16], target_scale: [16],
  "kind_state.weight": [16, 39], "kind_state.bias": [16], "token_score.weight": [514, 16], "kind_embed.weight": [16, 12],
  "kind_joint.0.weight": [64, 100], "kind_joint.0.bias": [64], "kind_joint.2.weight": [1, 64], "kind_joint.2.bias": [1],
  "state_proj.weight": [32, 39], "state_proj.bias": [32], "action_proj.weight": [32, 51], "action_proj.bias": [32],
  "target_joint.0.weight": [64, 108], "target_joint.0.bias": [64], "target_joint.2.weight": [1, 64], "target_joint.2.bias": [1],
}
export const optionReadoutSplits = ["early", "late"] as const
export const optionReadoutHeads = ["kind", "target"] as const
type OptionReadoutHead = Record<typeof optionReadoutHeads[number], number[][]>
export type OptionReadout = Record<typeof optionReadoutSplits[number], OptionReadoutHead>
const readoutWidth = 64
export const optionReadoutLimit = 0.5

export function zeroOptionReadout(): OptionReadout {
  const matrix = () => optionKinds.map(() => Array<number>(readoutWidth).fill(0))
  return { early: { kind: matrix(), target: matrix() }, late: { kind: matrix(), target: matrix() } }
}

export function validOptionReadout(value: unknown, bound = optionReadoutLimit): value is OptionReadout {
  if (!value || typeof value !== "object") return false
  const readout = value as OptionReadout
  return optionReadoutSplits.every(split => optionReadoutHeads.every(head => {
    const matrix = readout[split]?.[head]
    return Array.isArray(matrix) && matrix.length === optionKinds.length && matrix.every(row =>
      Array.isArray(row) && row.length === readoutWidth && row.every(weight => Number.isFinite(weight) && Math.abs(weight) <= bound))
  }))
}

const digest = (content: string | Buffer) => createHash("sha256").update(content).digest("hex")
const contentDigest = (value: unknown) => digest(JSON.stringify(value) ?? "")
const canonicalDigest = (value: unknown) => digest(JSON.stringify(value, (_key, child) =>
  child && typeof child === "object" && !Array.isArray(child)
    ? Object.fromEntries(Object.keys(child).sort().map(key => [key, child[key]])) : child) ?? "")
const schemaSha256 = canonicalDigest({ architecture, optionKinds, inputSchema, networkSchema, parameterShapes,
  stages: [releases.early.stages, releases.late.stages] })
const isSha256 = (value: unknown) => typeof value === "string" && /^[a-f0-9]{64}$/.test(value)

function finiteShape(value: unknown, [size, ...rest]: readonly number[]): boolean {
  return Array.isArray(value) && value.length === size && value.every(entry =>
    rest.length ? finiteShape(entry, rest) : typeof entry === "number" && Number.isFinite(entry))
}

function validHeadParameters(value: unknown): value is Parameters {
  if (!value || typeof value !== "object" || Object.keys(value).length !== Object.keys(parameterShapes).length) return false
  const parameters = value as Record<string, unknown>
  return Object.entries(parameterShapes).every(([name, shape]) => finiteShape(parameters[name], shape))
}

function compatibleReference(value: BareLearner) {
  const width = value.actor?.[0]?.length
  const prior = value.preparationActionPrior
  return value.version === 5 && value.factorizedActions === true && value.actionEffects === true &&
    value.preparationHistory === true && Number.isSafeInteger(value.updates) && value.updates >= 0 &&
    (width === 90 || width === 122) && finiteShape(value.encoder, [24, 38]) && finiteShape(value.actor, [16, width]) &&
    finiteShape(value.identity, [16, 512]) && finiteShape(value.steering, [2, width]) &&
    (finiteShape(value.critic, [42]) || finiteShape(value.critic, [54])) &&
    (value.kindOptions === undefined || finiteShape(value.kindOptions, [16, 49])) &&
    (value.moveIntents === undefined || finiteShape(value.moveIntents, [6, 42])) &&
    (value.lateBoardEffects === undefined || finiteShape(value.lateBoardEffects, [4, 12])) &&
    (value.fightActionPrior === undefined || finiteShape(value.fightActionPrior, [16])) &&
    (prior === undefined || !!prior && finiteShape(prior.weights, [16, 38]) && finiteShape(prior.reference, [16, 42]))
}

function matchesFields(value: Record<string, unknown> | undefined, expected: Record<string, unknown>) {
  return !!value && Object.entries(expected).every(([key, entry]) => JSON.stringify(value[key]) === JSON.stringify(entry))
}

function freezeTree<T>(value: T): T {
  if (value && typeof value === "object" && !Object.isFrozen(value)) {
    for (const child of Object.values(value)) freezeTree(child)
    Object.freeze(value)
  }
  return value
}

export function verifyFrozenOptionResidual(pack: FrozenOptionResidual): FrozenOptionResidual {
  const invalid = () => new Error("Invalid frozen option residual or reference checkpoint.")
  if (!pack?.reference || Object.hasOwn(pack.reference, "optionResidual") || Object.hasOwn(pack.reference, "optionReadout") ||
      Object.hasOwn(pack.reference, "moveVisitReadout") || Object.hasOwn(pack.reference, "earlyMarket")) {
    throw invalid()
  }
  if (pack.version === 1) {
    if (contentDigest(pack.reference) !== referenceContent ||
        pack.early?.sourceSha256 !== releases.early.file || contentDigest(pack.early.parameters) !== releases.early.content ||
        pack.late?.sourceSha256 !== releases.late.file || contentDigest(pack.late.parameters) !== releases.late.content) throw invalid()
  } else {
    if (pack.version !== 2 || pack.manifest?.schemaSha256 !== schemaSha256 ||
        canonicalDigest(pack.manifest) !== pack.manifestSha256 ||
        !isSha256(pack.manifest.reference?.sourceSha256) || !compatibleReference(pack.reference) ||
        canonicalDigest(pack.reference) !== pack.manifest.reference.contentSha256) throw invalid()
    for (const split of optionReadoutSplits) {
      const fingerprint = pack.manifest[split]
      const parameters = pack[split]?.parameters
      if (!isSha256(fingerprint?.sourceSha256) || fingerprint.referenceSha256 !== pack.manifest.reference.sourceSha256 ||
          JSON.stringify(fingerprint.fitStageRange) !== JSON.stringify(releases[split].stages) ||
          !validHeadParameters(parameters) || canonicalDigest(parameters) !== fingerprint.contentSha256) throw invalid()
    }
  }
  return freezeTree(pack)
}

export function readFrozenOptionResidual(basePath: string, earlyPath: string, latePath: string): FrozenOptionResidual {
  const referenceBytes = readFileSync(basePath)
  const referenceSha256 = digest(referenceBytes)
  const reference = JSON.parse(referenceBytes.toString("utf8")) as BareLearner
  function head(path: string, split: keyof typeof releases) {
    const source = readFileSync(path)
    const sourceSha256 = digest(source)
    const release = releases[split]
    const exported = JSON.parse(source.toString("utf8"))
    if (exported?.requiredBase?.sha256 !== referenceSha256) {
      throw new Error(`The ${split} option residual requires the exact reference checkpoint file used for fitting.`)
    }
    if (exported.schemaVersion !== 1 || exported.architecture !== architecture ||
        JSON.stringify(exported.fitStageRange) !== JSON.stringify(release.stages) ||
        JSON.stringify(exported.kindOrder) !== JSON.stringify(optionKinds) ||
        !matchesFields(exported.input, inputSchema) || !matchesFields(exported.network, networkSchema) ||
        !validHeadParameters(exported.parameters)) {
      throw new Error(`The ${split} option residual uses an incompatible feature schema.`)
    }
    return { sourceSha256, parameters: exported.parameters }
  }
  const early = head(earlyPath, "early")
  const late = head(latePath, "late")
  if (referenceSha256 === referenceFile && early.sourceSha256 === releases.early.file && late.sourceSha256 === releases.late.file) {
    return verifyFrozenOptionResidual({ version: 1, reference, early, late })
  }
  const fingerprint = (weights: LegacyHead, split: keyof typeof releases): HeadManifest => ({
    sourceSha256: weights.sourceSha256, contentSha256: canonicalDigest(weights.parameters),
    referenceSha256, fitStageRange: releases[split].stages,
  })
  const manifest = { schemaSha256, reference: { sourceSha256: referenceSha256, contentSha256: canonicalDigest(reference) },
    early: fingerprint(early, "early"), late: fingerprint(late, "late") }
  return verifyFrozenOptionResidual({ version: 2, reference, manifest, manifestSha256: canonicalDigest(manifest),
    early: { parameters: early.parameters }, late: { parameters: late.parameters } })
}

export function optionResidualSplit(state: readonly number[], stage: number) {
  if (state[16] !== 0 || !Number.isSafeInteger(stage) || stage < releases.early.stages[0] || stage > releases.late.stages[1]) return
  return stage <= releases.early.stages[1] ? "early" : "late"
}

function dot(weights: readonly number[], input: readonly number[]) {
  let sum = 0
  for (let index = 0; index < weights.length; index++) sum += weights[index] * input[index]
  return sum
}

const pad = (values: readonly number[] | undefined, size: number) =>
  Array.from({ length: size }, (_, index) => values?.[index] ?? 0)
const silu = (value: number) => value / (1 + Math.exp(-value))
// Every normalized vector has L2 norm at most one. Scores and derivatives use
// the same features, and the learned readout never changes the frozen layers.
const readoutFeature = (value: number) => value / (Math.sqrt(readoutWidth) * (1 + Math.abs(value)))

function linear(params: Parameters, name: string, inputs: number[]) {
  const weights = params[name + ".weight"] as number[][]
  const bias = params[name + ".bias"] as number[]
  return weights.map((row, index) => dot(row, inputs) + bias[index])
}

function mlp(params: Parameters, name: string, inputs: number[], readout?: number[], features?: number[]) {
  const hidden = linear(params, name + ".0", inputs).map(silu)
  const native = linear(params, name + ".2", hidden)[0]
  if (!readout) return native
  const normalized = features ?? []
  for (const [index, value] of hidden.entries()) normalized[index] = readoutFeature(value)
  return native + dot(readout, normalized)
}

// Fold the action projection and its context interaction into the first target
// layer once per decision. This avoids a second projection for each board move.
function fuseTarget(params: Parameters, context: number[], embeddings: number[][], trainable: boolean):
  (features: number[], kind: number, readout?: number[], collected?: number[]) => number {
  const first = params["target_joint.0.weight"] as number[][]
  const bias = params["target_joint.0.bias"] as number[]
  const second = (params["target_joint.2.weight"] as number[][])[0]
  const outputBias = (params["target_joint.2.bias"] as number[])[0]
  const actionWeights = params["action_proj.weight"] as number[][]
  const actionBias = params["action_proj.bias"] as number[]
  const mixedWeights = first.map(row => row.slice(0, 32).map((weight, index) => weight + row[64 + index] * context[index]))
  const fused = mixedWeights.map(row => {
    const features = new Float64Array(51)
    for (const [index, weight] of row.entries()) {
      const projection = actionWeights[index]
      for (let feature = 0; feature < features.length; feature++) features[feature] += weight * projection[feature]
    }
    return features
  })
  const sharedBias = first.map((row, hidden) => bias[hidden] + dot(row.slice(32, 64), context) + dot(mixedWeights[hidden], actionBias))
  const offsets = embeddings.map(embedding => first.map((row, hidden) => sharedBias[hidden] + dot(row.slice(96), embedding)))
  const activation = (features: number[], kind: number, hidden: number) => {
    let value = offsets[kind][hidden]
    const weights = fused[hidden]
    for (let feature = 0; feature < weights.length; feature++) value += weights[feature] * features[feature]
    return silu(value)
  }
  if (!trainable) return (features, kind) => {
    let output = outputBias
    for (let hidden = 0; hidden < fused.length; hidden++) output += second[hidden] * activation(features, kind, hidden)
    return output
  }
  return (features, kind, readout, collected) => {
    let output = outputBias
    let correction = 0
    for (let hidden = 0; hidden < fused.length; hidden++) {
      const value = activation(features, kind, hidden)
      output += second[hidden] * value
      const feature = readoutFeature(value)
      correction += readout![hidden] * feature
      if (collected) collected[hidden] = feature
    }
    return output + correction
  }
}

export function frozenOptionLogits(head: FixedHead, state: number[], extra: number[] | undefined,
  stage: number, options: Option[], referenceProbabilities: number[], readout?: OptionReadoutHead, collectReadout = false,
  targetKind?: Option["kind"]) {
  const params = head.parameters
  const embeddings = params["kind_embed.weight"] as number[][]
  const kindEvidence = params.kind_evidence as number[][]
  const kindScale = params.kind_scale as number[]
  const targetScale = params.target_scale as number[]
  const optionCross = params.option_cross as number[][]
  const optionLinear = params.option_linear as number[][]
  const tokenScore = params["token_score.weight"] as number[][]
  const scenario = state.concat(pad(extra, 20), stage / 30)
  const context = linear(params, "state_proj", scenario)
  const kindState = linear(params, "kind_state", scenario)
  const referenceLogs = referenceProbabilities.map(probability => Math.log(Math.max(probability, 1e-38)))
  const rowsByKind = optionKinds.map(() => [] as number[])
  for (const [index, option] of options.entries()) rowsByKind[optionKinds.indexOf(option.kind)].push(index)
  const targetIndex = targetKind === undefined ? undefined : optionKinds.indexOf(targetKind)
  const needsTargets = targetIndex === undefined || rowsByKind[targetIndex].length > 1
  const fused = needsTargets && options.length >= 64 ? fuseTarget(params, context, embeddings, readout !== undefined) : undefined
  const readoutFeatures = readout && collectReadout ? {
    kind: optionKinds.map(() => [] as number[]), target: options.map(() => [] as number[]),
  } : undefined
  const targets = options.map(() => 0)
  const kinds = rowsByKind.map((indices, kind) => {
    if (!indices.length) return -Infinity
    const logKindMass = Math.log(Math.max(1e-35, indices.reduce((sum, index) => sum + Math.exp(referenceLogs[index]), 0)))
    const maxima = Array<number>(24).fill(-Infinity)
    const minima = Array<number>(24).fill(Infinity)
    for (const index of indices) {
      const option = options[index]
      const details = pad(option.details, 24)
      for (const [feature, value] of details.entries()) {
        maxima[feature] = Math.max(maxima[feature], value)
        minima[feature] = Math.min(minima[feature], value)
      }
      if (targetIndex !== undefined && (kind !== targetIndex || !needsTargets)) continue
      const features = details.concat(pad(option.entities, 16), pad(option.lateBoardEffects, 6),
        option.bias ?? 0, option.kindBias ?? 0, (option.moveIntent ?? -1) / 6, Number(option.moveIntent !== undefined),
        Math.min(1, (option.tokens?.length ?? 0) / 4))
      const tokens = option.tokens?.slice(0, 4) ?? []
      // The fitted table includes a learned padding-row contribution.
      const tokenValue = tokens.reduce((sum, token) => sum + tokenScore[token + 1][kind], (4 - tokens.length) * tokenScore[0][kind]) /
        Math.max(1, tokens.length)
      let joint: number
      if (fused) joint = fused(features, kind, readout?.target[kind], readoutFeatures?.target[index])
      else {
        const action = linear(params, "action_proj", features)
        joint = mlp(params, "target_joint", action.concat(context, action.map((value, i) => value * context[i]), embeddings[kind]),
          readout?.target[kind], readoutFeatures?.target[index])
      }
      const cross = optionCross[kind].reduce((sum, weight, feature) => sum + weight * features[feature] * scenario[feature], 0)
      targets[index] = dot(optionLinear[kind], features) + cross + tokenValue +
        (1 + targetScale[kind]) * (referenceLogs[index] - logKindMass) + joint
    }
    const evidence = [Math.log1p(indices.length) / 6, ...maxima, ...minima]
    return kindState[kind] + dot(kindEvidence[kind], evidence) + (1 + kindScale[kind]) * logKindMass +
      mlp(params, "kind_joint", scenario.concat(evidence, embeddings[kind]), readout?.kind[kind], readoutFeatures?.kind[kind])
  })
  return { kinds, targets, readoutFeatures }
}
