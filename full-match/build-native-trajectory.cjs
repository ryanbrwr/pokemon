const { readFileSync, realpathSync } = require("node:fs")
const { dirname, join, resolve } = require("node:path")
const esbuild = require("esbuild")

const output = process.argv[2]
if (!output || process.argv.length !== 3) {
  throw new Error("Usage: node full-match/build-native-trajectory.cjs OUTPUT")
}

const selfPlay = realpathSync(join(__dirname, "self-play.ts"))
const helper = join(__dirname, "native-trajectory.cjs")

function replaceOnce(source, before, after) {
  const index = source.indexOf(before)
  if (index < 0 || source.indexOf(before, index + before.length) >= 0) {
    throw new Error("The native self-play trajectory hook no longer matches.")
  }
  return source.slice(0, index) + after + source.slice(index + before.length)
}

function overlay(source) {
  let result = 'import { startTrajectory, recordTrajectory, finishTrajectory, validateTrajectoryLaunch } from ' +
    JSON.stringify(helper) + "\n" + source
  const legalSelection = `      const selected = sampled.steering
        ? townSteeringAction(this.state.avatars.get(player.id)!, sampled.steering)
        : actions[sampled.index]
`
  result = replaceOnce(result, legalSelection, legalSelection +
    "      recordTrajectory(this, player, actions, options, state, sampled, selected, model =>\n        model && (usesExpandedObservation(model) || usesExpandedCritic(model))\n          ? this.policyBoardObservation(player, model) : undefined)\n")
  const seats = "      const seats = [...room.state.players.values()]\n"
  result = replaceOnce(result, seats, seats + "      startTrajectory(room, match.seed, seats, match.seats)\n")
  const finalResult = '      const spending = room.spendingRoot && match.spendingBranch'
  result = replaceOnce(result, finalResult, "      finishTrajectory(room)\n" + finalResult)
  const fullActionValidation = '  if (fullActions && !reinforcement && !rlEvaluation)'
  return replaceOnce(result, fullActionValidation,
    "  validateTrajectoryLaunch(reinforcement, fullActions)\n" + fullActionValidation)
}

let installed = false
esbuild.build({
  entryPoints: [selfPlay],
  bundle: true,
  platform: "node",
  format: "cjs",
  packages: "external",
  tsconfig: join(__dirname, "../tsconfig.full.json"),
  outfile: resolve(output),
  logLevel: "warning",
  plugins: [{
    name: "native-trajectory",
    setup(build) {
      build.onLoad({ filter: /\/self-play\.ts$/ }, ({ path }) => {
        if (path !== selfPlay) return
        const contents = overlay(readFileSync(path, "utf8"))
        installed = true
        return { contents, loader: "ts", resolveDir: dirname(path) }
      })
      build.onEnd(() => {
        if (!installed) return { errors: [{ text: "The trajectory bundle omitted native self-play." }] }
      })
    }
  }]
}).catch(() => { process.exitCode = 1 })
