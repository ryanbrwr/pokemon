// Survey hook for the Rust whole-game port (sim-rs/GAME.md §1): runs real headless self-play
// lobbies (full upstream GameRoom via full-match/self-play.ts) and records which upstream
// commands execute, how often, and per-phase OnUpdateCommand counts. Function-level call
// counts come from V8 precise coverage (NODE_V8_COVERAGE) and CPU share from --cpu-prof;
// sim-rs/game-survey/analyze.mjs maps both back to upstream source files via the bundle's
// source map.
//
// Build + run (from the lab root):
//   .full-upstream/node_modules/.bin/esbuild sim-rs/game-survey/survey-entry.ts --bundle --platform=node \
//     --format=cjs --packages=external --tsconfig=tsconfig.full.json --sourcemap \
//     --outfile=<scratch>/survey.cjs
//   PAC_SURVEY_DIR=<scratch>/counts NODE_V8_COVERAGE=<scratch>/cov NODE_PATH=$PWD/.upstream/node_modules \
//     node --enable-source-maps --cpu-prof --cpu-prof-dir=<scratch>/prof <scratch>/survey.cjs \
//     --candidate=full-match/benchmark/craft-v6.json --opponent=full-match/benchmark/craft-v6.json \
//     --seed=1900000001 --validation-games=2 --workers=2 --output=<scratch>/out
//   node sim-rs/game-survey/analyze.mjs <scratch> > sim-rs/game-parity-survey.json
//
// The hook never draws Math.random and never changes control flow.
import { mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"

const dir = process.env.PAC_SURVEY_DIR
if (dir) {
  mkdirSync(dir, { recursive: true })
  const commands = new Map<string, number>()
  const updates = new Map<string, number>()
  const counters = new Map<string, number>()
  const bump = (m: Map<string, number>, k: string) => m.set(k, (m.get(k) ?? 0) + 1)
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const { Dispatcher } = require("@colyseus/command")
  const dispatch = Dispatcher.prototype.dispatch
  Dispatcher.prototype.dispatch = function (this: any, command: any, payload: any) {
    const name = command?.constructor?.name ?? "?"
    bump(commands, name)
    if (name === "OnUpdateCommand") bump(updates, String(this.room?.state?.phase))
    return dispatch.call(this, command, payload)
  }
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const Simulation = require("../../.full-upstream/app/core/simulation").default
  const update = Simulation.prototype.update
  Simulation.prototype.update = function (this: any, dt: number) {
    bump(counters, "Simulation.update")
    return update.call(this, dt)
  }
  const start = Simulation.prototype.start
  Simulation.prototype.start = function (this: any, ...args: unknown[]) {
    bump(counters, this.redPlayer ? (this.isGhostBattle ? "fights.ghost" : "fights.pvp") : "fights.pve")
    return start.apply(this, args)
  }
  const flush = () => {
    if (!commands.size) return
    writeFileSync(join(dir, `survey-${process.pid}.json`), JSON.stringify({
      pid: process.pid, commands: Object.fromEntries(commands), updatesByPhase: Object.fromEntries(updates),
      counters: Object.fromEntries(counters),
    }))
  }
  // Pool.close() kills workers with SIGTERM: exit normally so coverage and CPU profiles are written.
  process.on("SIGTERM", () => { flush(); process.exit(0) })
  process.on("exit", flush)
}

// eslint-disable-next-line @typescript-eslint/no-require-imports
require("../../full-match/self-play")
