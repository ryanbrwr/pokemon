import { runNativeTrainer } from "./native-train"
import { readFileSync, renameSync, writeFileSync } from "node:fs"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { optionReadoutHeads, optionReadoutLimit, optionResidualSplit, type OptionReadout } from "./option-residual"
import { prepareLateReadoutDistribution, prepareOptionReadoutDistribution, readLearner, type Learner, type Option } from "./reinforcement"

type Split = keyof OptionReadout
type Menu = { stage: number; phase?: number; observation: number[]; options?: Option[];
  legalOptions?: { type: string }[]; criticInput?: number[] }
type Lobby = { seed: number; strata: { population: number; samples: Menu[] }[] }

function anchor(model: Learner, both: boolean) {
  const { updates, critic, optionReadout, ...frozen } = model
  return both ? JSON.stringify(frozen) : JSON.stringify([frozen, optionReadout?.early])
}

function menus(lobbies: Lobby[], split: Split, both: boolean) {
  return lobbies.flatMap(lobby => lobby.strata.flatMap(stratum => stratum.samples
    .filter(menu => {
      if (!both) return menu.options && menu.stage >= 14 && menu.stage <= 26
      if (!menu.options || optionResidualSplit(menu.observation, menu.stage) !== split) return false
      if (menu.phase !== GamePhaseState.PICK || !Array.isArray(menu.legalOptions) ||
          menu.legalOptions.length !== menu.options.length ||
          menu.legalOptions.some((action, index) => action.type !== menu.options![index].kind) ||
          !Number.isSafeInteger(stratum.population) || stratum.population < stratum.samples.length) {
        throw new Error("Both-readout calibration requires complete native PICK menus in their recorded order.")
      }
      return menu.options.length >= 2
    })
    .map(menu => ({ ...menu, options: menu.options!, weight: stratum.population / stratum.samples.length }))))
}

function calibrate(parent: Learner, proposal: Learner, split: Split, target: number, lobbies: Lobby[], project: boolean, both: boolean) {
  const prior = parent.optionReadout![split]
  const updated = proposal.optionReadout![split]
  let upper = Infinity
  for (const head of optionReadoutHeads) {
    for (const [row, weights] of prior[head].entries()) {
      for (const [column, from] of weights.entries()) {
        const direction = updated[head][row][column] - from
        if (!direction) continue
        upper = Math.min(upper, (Math.sign(direction) * optionReadoutLimit - from) / direction)
      }
    }
  }
  if (!Number.isFinite(upper) || !project && upper <= 0) throw new Error(`The update has no usable ${split} readout direction.`)

  const prepare = (fixtures: ReturnType<typeof menus>) => fixtures.map(menu => ({
    weight: menu.weight,
    kl: both ? prepareOptionReadoutDistribution(parent, menu.observation, menu.options, menu.criticInput, menu.stage, split)
      : prepareLateReadoutDistribution(parent, menu.observation, menu.options, menu.criticInput, menu.stage),
  }))
  const calibration = prepare(menus(lobbies.filter((_, index) => index % 4 !== 3), split, both))
  const confirmation = prepare(menus(lobbies.filter((_, index) => index % 4 === 3), split, both))
  if (!calibration.length || !confirmation.length) throw new Error("Missing calibration or confirmation menus.")

  function mix(head: typeof optionReadoutHeads[number], scale: number) {
    return prior[head].map((row, index) => row.map((from, column) => {
      const value = from + scale * (updated[head][index][column] - from)
      return project ? Math.max(-optionReadoutLimit, Math.min(optionReadoutLimit, value)) : value
    }))
  }
  const scaled = (scale: number): typeof prior => ({ kind: mix("kind", scale), target: mix("target", scale) })
  function divergence(head: typeof prior, fixtures: typeof calibration) {
    let sum = 0
    let weight = 0
    for (const menu of fixtures) {
      sum += (menu.kl?.(head) ?? 0) * menu.weight
      weight += menu.weight
    }
    return Math.max(0, sum / weight)
  }

  const ceiling = project ? 2 ** 26 : upper * (1 - 1e-10)
  let low = 0
  let high = Math.min(1, ceiling)
  while (high < ceiling && divergence(scaled(high), calibration) <= target) {
    low = high
    high = Math.min(ceiling, high * 2)
  }
  if (divergence(scaled(high), calibration) <= target) {
    low = high
  } else {
    for (let i = 0; i < 12; i++) {
      const middle = (low + high) / 2
      if (divergence(scaled(middle), calibration) <= target) low = middle
      else high = middle
    }
  }
  const candidate = scaled(low)
  const report = {
    scale: low, target, ceiling, project, lobbies: lobbies.length, calibrationMenus: calibration.length,
    confirmationMenus: confirmation.length, initialKl: divergence(updated, calibration),
    calibrationKl: divergence(candidate, calibration), confirmationKl: divergence(candidate, confirmation),
  }
  return { candidate, report }
}

function main() {
  const args = process.argv.slice(2)
  const project = args.includes("--project-coefficients")
  const both = args.includes("--both-option-readouts-only")
  const earlyArg = args.find(arg => arg.startsWith("--early-target-kl="))
  const [parentFile, proposalFile, output, targetArg, ...files] = args.filter(arg =>
    arg !== "--project-coefficients" && arg !== "--both-option-readouts-only" && !arg.startsWith("--early-target-kl="))
  const target = Number(targetArg)
  const earlyTarget = Number(earlyArg?.slice("--early-target-kl=".length))
  if (!parentFile || !proposalFile || !output || files.length < 4 || !(target > 0 && target <= .05) ||
      (both ? !(earlyTarget > 0 && earlyTarget <= .05) : earlyArg !== undefined)) {
    throw new Error("Usage: calibrate-late-readout PARENT PROPOSAL OUTPUT LATE_TARGET_KL LOBBY_JSON... [--both-option-readouts-only --early-target-kl=KL]")
  }

  const parent = readLearner(parentFile)
  const proposal = readLearner(proposalFile)
  if (!parent.optionReadout || !proposal.optionReadout || anchor(parent, both) !== anchor(proposal, both)) {
    throw new Error(both ? "The proposal must change only the two readouts and critic."
      : "The proposal must change only the late readout and critic.")
  }
  const lobbies = files.map(file => JSON.parse(readFileSync(file, "utf8")) as Lobby).sort((a, b) => a.seed - b.seed)
  if (new Set(lobbies.map(lobby => lobby.seed)).size !== lobbies.length) throw new Error("Duplicate calibration lobbies.")
  const late = calibrate(parent, proposal, "late", target, lobbies, project, both)
  const early = both ? calibrate(parent, proposal, "early", earlyTarget, lobbies, project, true) : undefined
  const candidate: Learner = {
    ...proposal,
    optionReadout: { early: early?.candidate ?? parent.optionReadout.early, late: late.candidate },
  }
  writeFileSync(output + ".tmp", JSON.stringify(candidate, null, 2) + "\n")
  readLearner(output + ".tmp")
  renameSync(output + ".tmp", output)
  console.log(JSON.stringify(early ? {
    early: early.report, late: late.report,
    calibrationSeeds: lobbies.filter((_, index) => index % 4 !== 3).map(lobby => lobby.seed),
    confirmationSeeds: lobbies.filter((_, index) => index % 4 === 3).map(lobby => lobby.seed),
  } : late.report))
}

if (process.env.PAC_TRAIN_REFERENCE === "1" || process.env.PAC_FLEET_REFERENCE === "1") main()
else runNativeTrainer("--calibrate-readout", process.argv.slice(2))
