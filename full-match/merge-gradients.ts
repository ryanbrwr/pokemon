import { runNativeTrainer } from "./native-train"
import { marketHeads, marketKinds, validMarketWeights, zeroMarket } from "./early-market"
import { createHash } from "node:crypto"
import { readFile, rename, writeFile } from "node:fs/promises"
import { applyLearnerGradient, contextSize, onlyOptionReadoutsUpdated, readLearner, type Learner } from "./reinforcement"
import { optionReadoutHeads, optionReadoutSplits, validOptionReadout, zeroOptionReadout } from "./option-residual"

type Shard = {
  seed: number
  games: number
  baseHash: string
  baseUpdates: number
  weight: number
  gradient: Learner
  trace: number
  decisionTrace?: number
  earlyTerminalThrough?: number
  terminalCritic?: boolean
  stopCriticEncoder?: boolean
  balancePhases: boolean
  balancePreparationStates?: boolean
  stage20TownEconomyOnly?: boolean
  earlyMarketOnly?: boolean
  bothOptionReadoutsOnly?: boolean
  foundation: boolean
  policy: unknown
  strategyStage?: number
  strategyOnly?: boolean
  lineupPolicy?: boolean
  lineupBias?: number
  lineupSelector?: boolean
  strategyWeight: number
  sparringHash?: string
  sparringBestWithinKind?: boolean
  scriptedOpponentHash?: string
  scriptedSeats?: number
  learnerSeats?: number
  scriptedParticipation?: number
  lateLearnersFromStage?: number
  lateLearnersThroughStage?: number
  targetTemperature?: number
  greedyTargetMix?: number
  trainRankedTargets?: boolean
  advantageExponential?: boolean
  spendingMacros?: boolean
  draftPolicy?: boolean
  fullActions?: boolean
  roundFeedback?: number
  roundFeedbackCraftOnly?: boolean
  prepReversalPenalty?: number
  frozenPlacementCredit?: boolean
  craftPlacementCredit?: boolean
}
const matrices = ["encoder", "actor", "identity", "steering"] as const
const cohort = (shard: Shard) => JSON.stringify([
  shard.trace, shard.decisionTrace ?? 1, shard.earlyTerminalThrough ?? 0, shard.terminalCritic ?? false,
  shard.stopCriticEncoder ?? false, shard.balancePhases, shard.balancePreparationStates ?? false, shard.foundation, shard.policy,
  shard.strategyStage ?? 0, shard.strategyOnly ?? false, shard.lineupPolicy ?? false, shard.lineupSelector ?? false, shard.lineupBias ?? .7, shard.strategyWeight,
  shard.sparringBestWithinKind ?? false, shard.scriptedOpponentHash, shard.scriptedSeats ?? 2, shard.learnerSeats ?? 4,
  shard.scriptedParticipation ?? 1, shard.lateLearnersFromStage ?? 0, shard.lateLearnersThroughStage ?? 0, shard.targetTemperature ?? 1, shard.greedyTargetMix ?? 0,
  shard.spendingMacros ?? false, shard.draftPolicy ?? false,
  shard.fullActions ?? false, shard.roundFeedback ?? 0, shard.roundFeedbackCraftOnly ?? false,
  shard.prepReversalPenalty ?? 0, shard.trainRankedTargets ?? false, shard.advantageExponential ?? false,
  shard.stage20TownEconomyOnly ?? false, shard.earlyMarketOnly ?? false,
  shard.frozenPlacementCredit ?? false, shard.craftPlacementCredit ?? false
])

async function main() {
  const args = process.argv.slice(2)
  const actorScaleArg = args.find(arg => arg.startsWith("--actor-scale="))
  const kindScaleArg = args.find(arg => arg.startsWith("--kind-actor-scale="))
  const lateOptionReadoutOnly = args.includes("--late-option-readout-only")
  const bothOptionReadoutsOnly = args.includes("--both-option-readouts-only")
  const stage20TownEconomyOnly = args.includes("--stage20-town-economy-only")
  const earlyMarketOnly = args.includes("--early-market-only")
  const schedulePath = args.find(arg => arg.startsWith("--sparring-schedule="))?.slice("--sparring-schedule=".length)
  const actorScale = Number(actorScaleArg?.split("=")[1] ?? "1")
  const kindActorScale = kindScaleArg === undefined ? actorScale : Number(kindScaleArg.split("=")[1])
  const [basePath, output, rateText, ...files] = args.filter(arg =>
    !arg.startsWith("--actor-scale=") && !arg.startsWith("--kind-actor-scale=") && !arg.startsWith("--sparring-schedule=") &&
    arg !== "--late-option-readout-only" && arg !== "--both-option-readouts-only" && arg !== "--stage20-town-economy-only" && arg !== "--early-market-only")
  const rate = Number(rateText)
  if (!basePath || !output || files.length < 2 || !Number.isFinite(rate) || rate <= 0 || rate > 2 ||
      [actorScale, kindActorScale].some(scale => !Number.isFinite(scale) || scale <= 0 || scale > 512)) {
    throw new Error("Usage: merge-gradients.ts BASE.json OUTPUT.json RATE SHARD.json SHARD.json ... [--actor-scale=1] [--kind-actor-scale=SCALE] [--late-option-readout-only | --both-option-readouts-only | --stage20-town-economy-only | --early-market-only]")
  }
  const model = readLearner(basePath)
  if (kindScaleArg !== undefined && !model.factorizedActions) {
    throw new Error("Independent action-kind updates require a factorized checkpoint.")
  }
  if (bothOptionReadoutsOnly && (!model.factorizedActions || !model.optionReadout || model.moveVisitReadout ||
      lateOptionReadoutOnly || stage20TownEconomyOnly || earlyMarketOnly)) {
    throw new Error("Both-readout updates require verified factorized option readouts and exclusive optimizer scope.")
  }
  if (lateOptionReadoutOnly && (!model.optionReadout || model.moveVisitReadout)) {
    throw new Error("A late-readout-only update requires a verified option readout checkpoint.")
  }
  const baseHash = createHash("sha256").update(JSON.stringify(model)).digest("hex")
  const shards: Shard[] = await Promise.all(files.map(async file => JSON.parse(await readFile(file, "utf8"))))
  shards.sort((a, b) => a.seed - b.seed)
  if (shards.some(shard => shard.craftPlacementCredit && (!bothOptionReadoutsOnly ||
      shard.bothOptionReadoutsOnly !== true || ![3, 4].includes(shard.scriptedSeats ?? 0) || !shard.scriptedOpponentHash ||
      (shard.scriptedParticipation ?? 1) !== 1))) {
    throw new Error("Craft placement gradients require three or four fixed scripted seats and both-readout updates.")
  }
  if (shards.some(shard => shard.bothOptionReadoutsOnly && !bothOptionReadoutsOnly) ||
      bothOptionReadoutsOnly && shards.some(shard => !shard.fullActions ||
        !Number.isFinite(shard.trace) || shard.trace < 0 || shard.trace > 1 ||
        shard.trace !== 1 && (!shard.terminalCritic || shard.roundFeedback || shard.craftPlacementCredit) ||
        (shard.decisionTrace ?? 1) !== 1 || shard.frozenPlacementCredit ||
        shard.roundFeedback && (!shard.roundFeedbackCraftOnly || !shard.scriptedOpponentHash ||
          ![3, 4].includes(shard.scriptedSeats ?? 0) || (shard.scriptedParticipation ?? 1) !== 1))) {
    throw new Error("Both-readout updates require matching full-action gradients with terminal critic targets for stage traces.")
  }
  if (shards.some(shard => (shard.earlyMarketOnly ?? false) !== earlyMarketOnly) ||
      earlyMarketOnly && (!model.earlyMarket || stage20TownEconomyOnly || lateOptionReadoutOnly || shards.some(shard => {
        const mix = shard.greedyTargetMix ?? 0
        return !shard.fullActions || shard.trace !== 1 || (shard.decisionTrace ?? 1) !== 1 || shard.roundFeedback ||
          shard.terminalCritic || shard.stopCriticEncoder || shard.earlyTerminalThrough || shard.balancePreparationStates ||
          shard.advantageExponential || shard.frozenPlacementCredit || shard.trainRankedTargets || shard.prepReversalPenalty ||
          !Number.isFinite(mix) || mix < 0 || mix >= 1 || mix > 0 && (shard.targetTemperature ?? 1) !== 1
      }))) {
    throw new Error("Early market merge requires the explicit mode and matching unshaped native terminal shards.")
  }
  if (shards.some(shard => (shard.stage20TownEconomyOnly ?? false) !== stage20TownEconomyOnly) ||
      stage20TownEconomyOnly && (!model.stage20TownEconomy || lateOptionReadoutOnly || shards.some(shard =>
        !shard.fullActions || shard.trace !== 1 || (shard.decisionTrace ?? 1) !== 1 || shard.roundFeedback ||
        shard.greedyTargetMix || (shard.targetTemperature ?? 1) !== 1 || shard.terminalCritic || shard.stopCriticEncoder ||
        shard.earlyTerminalThrough || shard.balancePreparationStates || shard.advantageExponential))) {
    throw new Error("Stage 20 town economy merge requires the explicit mode and matching native terminal shards.")
  }
  if (lateOptionReadoutOnly && shards.some(shard => shard.terminalCritic !== true &&
      (shard.trace !== 1 || (shard.decisionTrace ?? 1) !== 1 || (shard.roundFeedback ?? 0) !== 0))) {
    throw new Error("A late-readout-only update requires terminal critic gradients.")
  }
  if (model.moveVisitReadout && shards.some(shard => !shard.fullActions || shard.trace !== 1 ||
      (shard.decisionTrace ?? 1) !== 1 || shard.roundFeedback || shard.frozenPlacementCredit ||
      shard.trainRankedTargets || shard.prepReversalPenalty)) {
    throw new Error("Preparation revisit gradients require stochastic full actions and unshaped terminal returns.")
  }
  if (model.moveVisitReadout && shards.some(shard => {
    const mix = shard.greedyTargetMix ?? 0
    return !Number.isFinite(mix) || mix < 0 || mix >= 1 || mix > 0 && (shard.targetTemperature ?? 1) !== 1
  })) {
    throw new Error("Greedy revisit mixing requires a fraction below one and ordinary target temperature.")
  }
  const schedule: Record<string, string> | undefined = schedulePath
    ? JSON.parse(await readFile(schedulePath, "utf8")) : undefined
  if (schedule && (Object.keys(schedule).length !== shards.length ||
      shards.some(shard => !Object.hasOwn(schedule, shard.seed) || typeof schedule[shard.seed] !== "string"))) {
    throw new Error("The sparring schedule must cover every shard seed.")
  }
  const opponents = new Map([...new Set(Object.values(schedule ?? {}))].map(path =>
    [path, createHash("sha256").update(JSON.stringify(readLearner(path))).digest("hex")]))
  const gradient = structuredClone(model)
  for (const key of matrices) for (const row of gradient[key]) row.fill(0)
  if (gradient.kindOptions) for (const row of gradient.kindOptions) row.fill(0)
  if (gradient.moveIntents) for (const row of gradient.moveIntents) row.fill(0)
  if (gradient.lateBoardEffects) for (const row of gradient.lateBoardEffects) row.fill(0)
  if (gradient.optionReadout) gradient.optionReadout = zeroOptionReadout()
  if (gradient.moveVisitReadout) for (const row of gradient.moveVisitReadout) row.fill(0)
  if (gradient.stage20TownEconomy) for (const row of gradient.stage20TownEconomy) row.fill(0)
  if (gradient.earlyMarket) gradient.earlyMarket = zeroMarket()
  gradient.critic.fill(0)

  const add = (target: number[], source: number[]) => {
    if (!Array.isArray(source) || target.length !== source.length || !source.every(Number.isFinite)) {
      throw new Error("Invalid gradient dimensions or values.")
    }
    for (const [i, weight] of source.entries()) target[i] += weight
  }
  for (const [index, shard] of shards.entries()) {
    const previous = shards[index - 1]
    const expectedOpponent = schedule ? opponents.get(schedule[shard.seed]) : shards[0].sparringHash
    if (shard.baseHash !== baseHash || shard.baseUpdates !== model.updates ||
        cohort(shard) !== cohort(shards[0]) || shard.sparringHash !== expectedOpponent || !Number.isSafeInteger(shard.seed) ||
        ![2, 4].includes(shard.learnerSeats ?? 4) ||
        !Number.isSafeInteger(shard.games) || shard.games < 1 ||
        previous && previous.seed + previous.games > shard.seed ||
        !Number.isFinite(shard.weight) || shard.weight < 0 || (!stage20TownEconomyOnly && !earlyMarketOnly && shard.weight === 0)) {
      throw new Error("Gradient shards must share a checkpoint and rollout settings and use disjoint seeds.")
    }
    add(gradient.critic, shard.gradient.critic)
    for (const key of matrices) {
      if (!Array.isArray(shard.gradient[key]) || shard.gradient[key].length !== gradient[key].length) {
        throw new Error("Invalid gradient matrix.")
      }
      gradient[key].forEach((row, i) => add(row, shard.gradient[key][i]))
    }
    if (Boolean(gradient.kindOptions) !== Boolean(shard.gradient.kindOptions) ||
        gradient.kindOptions?.length !== shard.gradient.kindOptions?.length) {
      throw new Error("Invalid action-kind evidence gradient dimensions.")
    }
    gradient.kindOptions?.forEach((row, i) => add(row, shard.gradient.kindOptions![i]))
    if (Boolean(gradient.moveIntents) !== Boolean(shard.gradient.moveIntents) ||
        gradient.moveIntents?.length !== shard.gradient.moveIntents?.length) {
      throw new Error("Invalid move intent gradient dimensions.")
    }
    gradient.moveIntents?.forEach((row, i) => add(row, shard.gradient.moveIntents![i]))
    if (Boolean(gradient.lateBoardEffects) !== Boolean(shard.gradient.lateBoardEffects) ||
        gradient.lateBoardEffects?.length !== shard.gradient.lateBoardEffects?.length) {
      throw new Error("Invalid late board effect gradient dimensions.")
    }
    gradient.lateBoardEffects?.forEach((row, i) => add(row, shard.gradient.lateBoardEffects![i]))
    if ((gradient.optionReadout !== undefined) !== (shard.gradient.optionReadout !== undefined) ||
        gradient.optionReadout && !validOptionReadout(shard.gradient.optionReadout, Infinity)) {
      throw new Error("Invalid option readout gradient dimensions or values.")
    }
    if (gradient.optionReadout) for (const split of optionReadoutSplits) for (const head of optionReadoutHeads) {
      gradient.optionReadout[split][head].forEach((row, i) => add(row, shard.gradient.optionReadout![split][head][i]))
    }
    if (Boolean(gradient.moveVisitReadout) !== Boolean(shard.gradient.moveVisitReadout) ||
        gradient.moveVisitReadout?.length !== shard.gradient.moveVisitReadout?.length) {
      throw new Error("Invalid preparation revisit gradient dimensions.")
    }
    gradient.moveVisitReadout?.forEach((row, i) => add(row, shard.gradient.moveVisitReadout![i]))
    if (Boolean(gradient.stage20TownEconomy) !== Boolean(shard.gradient.stage20TownEconomy) ||
        gradient.stage20TownEconomy?.length !== shard.gradient.stage20TownEconomy?.length) {
      throw new Error("Invalid stage 20 town economy gradient dimensions.")
    }
    gradient.stage20TownEconomy?.forEach((row, i) => add(row, shard.gradient.stage20TownEconomy![i]))
    if ((gradient.earlyMarket !== undefined) !== (shard.gradient.earlyMarket !== undefined) ||
        gradient.earlyMarket && !validMarketWeights(shard.gradient.earlyMarket, Infinity)) {
      throw new Error("Invalid early market gradient dimensions or values.")
    }
    if (gradient.earlyMarket) for (const kind of marketKinds) for (const head of marketHeads) {
      add(gradient.earlyMarket[kind][head], shard.gradient.earlyMarket![kind][head])
    }
  }
  const weight = shards.reduce((sum, shard) => sum + shard.weight, 0)
  gradient.actor = gradient.actor.map(row =>
    row.map((value, feature) => value * (feature < contextSize ? kindActorScale : actorScale)))
  gradient.identity = gradient.identity.map(row => row.map(value => value * actorScale))
  if (gradient.kindOptions) {
    gradient.kindOptions = gradient.kindOptions.map(row => row.map(value => value * kindActorScale))
  }
  if (gradient.moveIntents) {
    gradient.moveIntents = gradient.moveIntents.map(row => row.map(value => value * actorScale))
  }
  if (gradient.lateBoardEffects) {
    gradient.lateBoardEffects = gradient.lateBoardEffects.map(row => row.map(value => value * actorScale))
  }
  if (gradient.optionReadout) for (const split of optionReadoutSplits) {
    gradient.optionReadout[split].kind = gradient.optionReadout[split].kind.map(row => row.map(value => value * kindActorScale))
    gradient.optionReadout[split].target = gradient.optionReadout[split].target.map(row => row.map(value => value * actorScale))
  }
  if (gradient.moveVisitReadout) {
    gradient.moveVisitReadout = gradient.moveVisitReadout.map(row => row.map(value => value * actorScale))
  }
  if (earlyMarketOnly) for (const kind of marketKinds) {
    gradient.earlyMarket![kind].kind = gradient.earlyMarket![kind].kind.map(value => value * kindActorScale)
    gradient.earlyMarket![kind].target = gradient.earlyMarket![kind].target.map(value => value * actorScale)
  }
  const updated = earlyMarketOnly
    ? applyLearnerGradient(model, gradient, rate / Math.max(1, weight), 1, false, true)
    : stage20TownEconomyOnly
    ? applyLearnerGradient(model, gradient, rate / Math.max(1, weight), kindActorScale, true)
    : applyLearnerGradient(model, gradient, rate / weight)
  // Restore frozen fields from the original checkpoint. Even a zero gradient
  // could otherwise change a weight through the shared optimizer's clamp.
  const trained: Learner = lateOptionReadoutOnly || bothOptionReadoutsOnly
    ? onlyOptionReadoutsUpdated(model, updated, bothOptionReadoutsOnly) : updated
  await writeFile(output + ".tmp", JSON.stringify(trained, null, 2) + "\n")
  await rename(output + ".tmp", output)
  console.log(JSON.stringify({
    update: trained.updates, baseHash, games: shards.reduce((sum, shard) => sum + shard.games, 0),
    shards: shards.length, effectiveDecisions: Math.round(weight), rate, actorScale,
    ...(kindScaleArg === undefined ? {} : { kindActorScale }),
    ...(shards[0].learnerSeats === 2 ? { learnerSeats: 2 } : {}),
    ...(model.optionReadout ? { optionReadout: true } : {}),
    ...(model.moveVisitReadout ? { moveVisitReadout: true } : {}),
    ...((model.moveVisitReadout || earlyMarketOnly) && shards[0].greedyTargetMix
      ? { greedyTargetMix: shards[0].greedyTargetMix } : {}),
    ...(lateOptionReadoutOnly ? { lateOptionReadoutOnly: true } : {}),
    ...(bothOptionReadoutsOnly ? { bothOptionReadoutsOnly: true } : {}),
    ...(bothOptionReadoutsOnly && shards[0].trace !== 1 ? {
      placementTrace: shards[0].trace, terminalCritic: true,
    } : {}),
    ...(shards[0].craftPlacementCredit ? { craftPlacementCredit: true } : {}),
    ...(stage20TownEconomyOnly ? { stage20TownEconomyOnly: true } : {}),
    ...(earlyMarketOnly ? { earlyMarketOnly: true } : {}),
    checkpointHash: createHash("sha256").update(JSON.stringify(trained)).digest("hex")
  }))
}
if (process.env.PAC_TRAIN_REFERENCE === "1" || process.env.PAC_FLEET_REFERENCE === "1") void main().catch(error => { console.error(error); process.exitCode = 1 })
else runNativeTrainer("--merge-gradients", process.argv.slice(2))
