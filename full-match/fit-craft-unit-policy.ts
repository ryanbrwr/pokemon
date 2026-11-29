import { runNativeTrainer } from "./native-train"
import { createHash } from "node:crypto"
import { createReadStream } from "node:fs"
import { readFile, mkdir, writeFile, rename } from "node:fs/promises"
import { createInterface } from "node:readline"
import { join } from "node:path"
import { createGunzip } from "node:zlib"
import { imitationMenuProbabilities, readLearner, type Decision, type Learner, type Option } from "./reinforcement"
import { annotateUnitImitation, imitationFeatures, sparseDot, unitFeatureWidth,
  type UnitContext, type UnitImitation } from "./unit-imitation"
import type { Action } from "./room"

type Sample = Decision & { unitContext: UnitContext; actions: Action[]; stage: number; repositionIndices?: number[] }
type Kind = Option["kind"]
type Sparse = Parameters<typeof sparseDot>[1]
type Shard = { path: string; seeds: number[]; split: "train" | "holdout" }
type Menu = { indices: Map<Kind, number[]>; kind: Kind; kinds: Kind[] }
type Metric = { count: number; kindCorrect: number; targetCorrect: number; kindLoss: number; targetLoss: number }

const hash = (content: Buffer) => createHash("sha256").update(content).digest("hex")
const distribution = (logits: number[]) => {
  const peak = Math.max(...logits)
  const weights = logits.map(score => Math.exp(score - peak))
  const total = weights.reduce((sum, weight) => sum + weight, 0)
  return weights.map(weight => weight / total)
}

async function* archive(shard: Shard) {
  const receipt = JSON.parse(await readFile(shard.path.replace(/\.gz$/, ".receipt.json"), "utf8"))
  const checksum = createHash("sha256")
  for await (const chunk of createReadStream(shard.path)) checksum.update(chunk)
  if (receipt.archiveSha256 !== checksum.digest("hex") || String(receipt.seeds) !== String(shard.seeds)) {
    throw new Error("Corpus shard differs from its receipt: " + shard.path)
  }
  const input = createReadStream(shard.path)
  const decompressed = createGunzip()
  input.on("error", error => decompressed.destroy(error))
  const lines = createInterface({ input: input.pipe(decompressed), crlfDelay: Infinity })
  let header = false
  for await (const line of lines) {
    const row = JSON.parse(line)
    if (!header) {
      const expected = shard.seeds.flatMap(seed => [seed, seed])
      if (row.format !== 1 || String(row.results.map((game: { seed: number }) => game.seed)) !== String(expected)) {
        throw new Error("Corpus shard contains unexpected lobby seeds: " + shard.path)
      }
      header = true
    } else yield row.decision as Sample
  }
  if (!header) throw new Error("Corpus shard is missing its schedule: " + shard.path)
}

function maskSample(sample: Sample, budget: boolean): Sample | undefined {
  if (!budget || !sample.repositionIndices?.length) return sample
  const masked = new Set(sample.repositionIndices)
  if (masked.has(sample.chosen)) return
  const keep = (_event: unknown, index: number) => !masked.has(index)
  const chosen = sample.chosen - sample.repositionIndices.filter(index => index < sample.chosen).length
  return { ...sample, chosen, actions: sample.actions.filter(keep),
    options: sample.options.filter(keep), actorTarget: sample.actorTarget?.filter(keep) }
}

function menuFor(sample: Sample): Menu {
  const indices = new Map<Kind, number[]>()
  for (const [index, { kind }] of sample.options.entries()) {
    if (!indices.has(kind)) indices.set(kind, [])
    indices.get(kind)!.push(index)
  }
  return { indices, kind: sample.options[sample.chosen].kind, kinds: [...indices.keys()] }
}

function prior(model: Learner, sample: Sample, menu: Menu) {
  const { state, options, criticInput, stage } = sample
  const probabilities = imitationMenuProbabilities(model, state, options, menu.kind, criticInput, stage)
  const target = menu.indices.get(menu.kind)!
  return {
    kind: menu.kinds.map(kind => Math.log(Math.max(1e-30, probabilities[menu.indices.get(kind)![0]].kindMass))),
    target: target.map(index => Math.log(Math.max(1e-30, probabilities[index].target))),
    chosenKind: menu.kinds.indexOf(menu.kind),
    chosenTarget: target.indexOf(sample.chosen),
  }
}

function train(model: UnitImitation, baseline: Learner, sample: Sample, rate: number) {
  const menu = menuFor(sample)
  const base = prior(baseline, sample, menu)
  const features = imitationFeatures(sample.unitContext, sample.state, sample.criticInput)
  const targetFeatures = menu.indices.get(menu.kind)!.map(index => features.target(sample.actions[index], sample.options[index]))
  const kindProbabilities = distribution(base.kind.map((logit, index) =>
    logit + sparseDot(model.kind[menu.kinds[index]], features.kind)))
  const targetProbabilities = distribution(base.target.map((logit, index) =>
    logit + sparseDot(model.target[menu.kind], targetFeatures[index])))
  function update(weights: number[], features: Sparse, error: number) {
    for (const [column, value] of features) {
      weights[column] = Math.max(-8, Math.min(8, weights[column] + rate * (error * value - .0004 * weights[column])))
    }
  }
  for (const [index, kind] of menu.kinds.entries()) {
    const row = model.kind[kind] ??= Array<number>(unitFeatureWidth).fill(0)
    update(row, features.kind, Number(index === base.chosenKind) - kindProbabilities[index])
  }
  if (targetFeatures.length > 1) {
    const row = model.target[menu.kind] ??= Array<number>(unitFeatureWidth).fill(0)
    for (const [index, features] of targetFeatures.entries()) {
      update(row, features, Number(index === base.chosenTarget) - targetProbabilities[index])
    }
  }
}

function assess(metrics: Map<Kind, Metric>, model: Learner, sample: Sample, menu: Menu) {
  const options = model.unitImitation ? sample.options.map(option => ({ ...option })) : sample.options
  const { state, criticInput } = sample
  if (model.unitImitation) annotateUnitImitation(model.unitImitation, sample.unitContext, state, criticInput, sample.actions, options, menu.kind)
  const scored = prior(model, { ...sample, options }, menu)
  const row = metrics.get(menu.kind) ?? { count: 0, kindCorrect: 0, targetCorrect: 0, kindLoss: 0, targetLoss: 0 }
  row.count++
  row.kindCorrect += Number(scored.kind.indexOf(Math.max(...scored.kind)) === scored.chosenKind)
  row.targetCorrect += Number(scored.target.indexOf(Math.max(...scored.target)) === scored.chosenTarget)
  row.kindLoss -= scored.kind[scored.chosenKind]
  row.targetLoss -= scored.target[scored.chosenTarget]
  metrics.set(menu.kind, row)
}

function summarize(metrics: Map<Kind, Metric>) {
  const rows = [...metrics.values()]
  const decisions = rows.reduce((sum, row) => sum + row.count, 0)
  if (!decisions) throw new Error("The held-out data contains no labeled menus.")
  const byKind = Object.fromEntries([...metrics].map(([kind, metric]) => [kind, {
    decisions: metric.count, kindAgreement: metric.kindCorrect / metric.count,
    conditionalTargetAgreement: metric.targetCorrect / metric.count,
    jointLoss: (metric.kindLoss + metric.targetLoss) / metric.count,
  }]))
  return { decisions, byKind,
    macroKindAgreement: rows.reduce((sum, row) => sum + row.kindCorrect / row.count, 0) / rows.length,
    jointLoss: rows.reduce((sum, row) => sum + row.kindLoss + row.targetLoss, 0) / decisions,
  }
}

async function atomic(path: string, value: unknown) {
  await writeFile(path + ".pending", JSON.stringify(value) + "\n")
  await rename(path + ".pending", path)
}

async function main() {
  const args = process.argv.slice(2)
  const decoderOption = args.find(value => value.startsWith("--decoder="))
  const interventions = { A: null, B: "budget", C: "formation", D: "both" }
  const arm = decoderOption?.slice("--decoder=".length)
  if (arm && !Object.hasOwn(interventions, arm)) throw new Error("Choose decoder A, B, C, or D.")
  const [output, basePath, residualPath, ...corpora] = args.filter(arg => arg !== decoderOption)
  if (!output || !basePath || !residualPath || !corpora.length) {
    throw new Error("Usage: fit-craft-unit-policy.ts OUTPUT WAVE122 EXISTING_RESIDUAL CORPUS [RECOVERY ...]")
  }
  const baseline = readLearner(basePath)
  const residual = readLearner(residualPath)
  if (baseline.unitImitation || residual.unitImitation) throw new Error("Provide frozen baselines without a unit imitation head.")
  const model: UnitImitation = { version: 1, kind: {}, target: {} }
  const shards: Shard[] = []
  const sources: string[] = []
  const usedSeeds = new Set<number>()
  let decoder: string | null | undefined = arm ? interventions[arm as keyof typeof interventions] : undefined
  const hasBudget = (intervention?: string | null) => intervention === "budget" || intervention === "both"
  let fullTeacherCorpus = false
  for (const corpus of corpora) {
    const content = await readFile(join(corpus, "manifest.json"))
    const report = JSON.parse(await readFile(join(corpus, "report.json"), "utf8"))
    const manifest = JSON.parse(content.toString())
    if (report.manifestSha256 !== hash(content)) throw new Error("Corpus report and manifest disagree: " + corpus)
    decoder ??= arm === "A" ? null : manifest.intervention
    if ((manifest.phase.startsWith("recovery") && manifest.intervention !== decoder)
      || (hasBudget(manifest.intervention) && !hasBudget(decoder))) {
      throw new Error("Recovery corpora must match the selected decoder. A filtered corpus cannot restore missing actions.")
    }
    const games = 2 * (manifest.schedule as [number, number, string][]).reduce((sum, entry) => sum + entry[1], 0)
    if (games !== report.games) throw new Error("Corpus report and schedule have different game counts.")
    fullTeacherCorpus ||= manifest.phase === "teacher" && games === 2_000
    sources.push(report.manifestSha256)
    for (const [start, count, split] of manifest.schedule as [number, number, "train" | "holdout"][]) {
      const seeds = Array.from({ length: count }, (_, offset) => start + offset)
      for (const seed of seeds) {
        if (usedSeeds.has(seed)) throw new Error("A mirrored seed was assigned more than once: " + seed)
        usedSeeds.add(seed)
      }
      shards.push({ path: join(corpus, split, start + ".jsonl.gz"), seeds, split })
    }
  }
  const training = shards.filter(shard => shard.split === "train")
  const holdout = shards.filter(shard => shard.split === "holdout")
  if (!training.length || !holdout.length) throw new Error("Provide seed-disjoint training and held-out corpus shards.")
  const epochs = 2
  let trainingMenus = 0
  for (let epoch = 0; epoch < epochs; epoch++) {
    const schedule = epoch % 2 ? [...training].reverse() : training
    for (const [index, shard] of schedule.entries()) {
      for await (const recorded of archive(shard)) {
        const sample = maskSample(recorded, hasBudget(decoder))
        if (!sample) continue
        train(model, baseline, sample, .022 / (epoch + 1))
        if (!epoch) trainingMenus++
      }
      if (index % 16 === 0 || index === schedule.length - 1) {
        console.log("Training epoch", epoch + 1, "shards", index + 1, "/", schedule.length)
      }
    }
  }
  const candidate: Learner = { ...baseline, unitImitation: model }
  const metrics = { Wave122: new Map<Kind, Metric>(), existingResidual: new Map<Kind, Metric>(), candidate: new Map<Kind, Metric>() }
  for (const shard of holdout) for await (const recorded of archive(shard)) {
    const sample = maskSample(recorded, hasBudget(decoder))
    if (!sample) continue
    const menu = menuFor(sample)
    assess(metrics.Wave122, baseline, sample, menu)
    assess(metrics.existingResidual, residual, sample, menu)
    assess(metrics.candidate, candidate, sample, menu)
  }
  const heldOut = { Wave122: summarize(metrics.Wave122), existingResidual: summarize(metrics.existingResidual),
    candidate: summarize(metrics.candidate) }
  const heldOutGatePassed = [heldOut.Wave122, heldOut.existingResidual].every(control =>
    heldOut.candidate.macroKindAgreement > control.macroKindAgreement && heldOut.candidate.jointLoss < control.jointLoss)
  await mkdir(output, { recursive: true })
  const checkpoint = join(output, "checkpoint.json")
  await atomic(checkpoint, candidate)
  await atomic(join(output, "fit.json"), { checkpointSha256: hash(await readFile(checkpoint)), sources,
    intervention: decoder, fullTeacherCorpus, epochs, trainingMenus, trainingSeeds: training.flatMap(shard => shard.seeds),
    holdoutSeeds: holdout.flatMap(shard => shard.seeds), heldOut, heldOutGatePassed })
  console.log("Held-out gate passed:", heldOutGatePassed)
}

if (process.env.PAC_TRAIN_REFERENCE !== "1") {
  runNativeTrainer("--fit-craft-unit-policy", process.argv.slice(2))
} else void main().catch(error => {
  console.error(error)
  process.exitCode = 1
})
