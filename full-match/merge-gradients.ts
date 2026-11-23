import { createHash } from "node:crypto"
import { readFile, rename, writeFile } from "node:fs/promises"
import { applyLearnerGradient, readLearner, type Learner } from "./reinforcement"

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
  balancePhases: boolean
  foundation: boolean
  policy: unknown
  strategyWeight: number
  sparringHash?: string
  sparringBestWithinKind?: boolean
  scriptedOpponentHash?: string
  scriptedSeats?: number
  targetTemperature?: number
  spendingMacros?: boolean
  draftPolicy?: boolean
  fullActions?: boolean
  roundFeedback?: number
}
const matrices = ["encoder", "actor", "identity", "steering"] as const
const cohort = (shard: Shard) => JSON.stringify([
  shard.trace, shard.decisionTrace ?? 1, shard.earlyTerminalThrough ?? 0, shard.balancePhases, shard.foundation, shard.policy, shard.strategyWeight,
  shard.sparringBestWithinKind ?? false, shard.scriptedOpponentHash, shard.scriptedSeats ?? 2, shard.targetTemperature ?? 1,
  shard.spendingMacros ?? false, shard.draftPolicy ?? false,
  shard.fullActions ?? false, shard.roundFeedback ?? 0
])

async function main() {
  const args = process.argv.slice(2)
  const actorScaleArg = args.find(arg => arg.startsWith("--actor-scale="))
  const schedulePath = args.find(arg => arg.startsWith("--sparring-schedule="))?.slice("--sparring-schedule=".length)
  const actorScale = Number(actorScaleArg?.split("=")[1] ?? "1")
  const [basePath, output, rateText, ...files] = args.filter(arg =>
    !arg.startsWith("--actor-scale=") && !arg.startsWith("--sparring-schedule="))
  const rate = Number(rateText)
  if (!basePath || !output || files.length < 2 || !Number.isFinite(rate) || rate <= 0 || rate > 2 || !Number.isFinite(actorScale) || actorScale <= 0 || actorScale > 512) {
    throw new Error("Usage: merge-gradients.ts BASE.json OUTPUT.json RATE SHARD.json SHARD.json ... [--actor-scale=1]")
  }
  const model = readLearner(basePath)
  const baseHash = createHash("sha256").update(JSON.stringify(model)).digest("hex")
  const shards: Shard[] = await Promise.all(files.map(async file => JSON.parse(await readFile(file, "utf8"))))
  shards.sort((a, b) => a.seed - b.seed)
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
        !Number.isSafeInteger(shard.games) || shard.games < 1 ||
        previous && previous.seed + previous.games > shard.seed ||
        !Number.isFinite(shard.weight) || shard.weight <= 0) {
      throw new Error("Gradient shards must share a checkpoint and rollout settings and use disjoint seeds.")
    }
    add(gradient.critic, shard.gradient.critic)
    for (const key of matrices) {
      if (!Array.isArray(shard.gradient[key]) || shard.gradient[key].length !== gradient[key].length) {
        throw new Error("Invalid gradient matrix.")
      }
      gradient[key].forEach((row, i) => add(row, shard.gradient[key][i]))
    }
  }
  const weight = shards.reduce((sum, shard) => sum + shard.weight, 0)
  for (const key of ["actor", "identity"] as const) {
    gradient[key] = gradient[key].map(row => row.map(value => value * actorScale))
  }
  const trained = applyLearnerGradient(model, gradient, rate / weight)
  await writeFile(output + ".tmp", JSON.stringify(trained, null, 2) + "\n")
  await rename(output + ".tmp", output)
  console.log(JSON.stringify({
    update: trained.updates, baseHash, games: shards.reduce((sum, shard) => sum + shard.games, 0),
    shards: shards.length, effectiveDecisions: Math.round(weight), rate, actorScale,
    checkpointHash: createHash("sha256").update(JSON.stringify(trained)).digest("hex")
  }))
}
void main().catch(error => { console.error(error); process.exitCode = 1 })
