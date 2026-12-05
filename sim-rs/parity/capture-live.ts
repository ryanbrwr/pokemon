// Captures every fight of real headless self-play lobbies (the full upstream GameRoom, all
// eight seats, PvE rounds, ghosts, special rules) as parity cases.
//
// The entry bundles this hook together with full-match/self-play.ts, so the hook patches the
// same upstream classes the lobby uses, in the parent and in every forked worker.
//
// Build + run (from the lab root):
//   .full-upstream/node_modules/.bin/esbuild sim-rs/parity/capture-live.ts --bundle --platform=node \
//     --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=sim-rs/parity/.capture.cjs
//   PAC_CAPTURE_DIR=sim-rs/parity/data/live NODE_PATH=$PWD/.upstream/node_modules node sim-rs/parity/.capture.cjs \
//     --candidate=full-match/benchmark/craft-v5.json --opponent=full-match/benchmark/craft-v5.json \
//     --seed=1900000001 --validation-games=8 --workers=8 --output=<scratch dir>
//   then: tsx ... sim-rs/parity/merge-live.ts sim-rs/parity/data/live sim-rs/parity/data/live-cases.jsonl
import { appendFileSync, mkdirSync } from "node:fs"
import { join } from "node:path"
import Player from "../../.full-upstream/app/models/colyseus-models/player"
import Simulation from "../../.full-upstream/app/core/simulation"
import { captureSide } from "../../replays"
import type { Side, Unit } from "../../types"

const dir = process.env.PAC_CAPTURE_DIR
if (dir) {
  mkdirSync(dir, { recursive: true })
  const file = join(dir, `cases-${process.pid}.jsonl`)
  // Boards are captured when the room calls registerPlayedPokemons at the very start of
  // initializeFightingPhase: before matchups, getWeather, Simulation constructors and the
  // beforeSimulationStart hooks that mutate board models.
  const pending = new Map<string, { side: Side }>()
  // Player state that fights read but a board snapshot (captureSide) does not carry.
  const playerState = (p: any) => ({
    life: p.life, money: p.money, streak: p.streak, maxInterest: p.maxInterest, map: p.map,
    groundHoles: [...p.groundHoles], berryTreesStages: [...p.berryTreesStages], buriedItems: [...p.buriedItems],
    weatherRocks: [...p.weatherRocks], tms: [...p.tms], scarvesItems: [...p.scarvesItems],
    regionalPokemons: [...p.regionalPokemons], pokemonsPlayed: [...p.pokemonsPlayed], titles: [...p.titles],
    flowerPots: p.flowerPots.map((f: any) => ({ name: f.name, stars: f.stars, hp: f.hp, maxHP: f.maxHP, atk: f.atk, def: f.def, speDef: f.speDef, ap: f.ap, items: [...f.items] })),
    isBot: p.isBot, shopFreeRolls: p.shopFreeRolls, atlasUnlockedNodes: [...p.atlasManager.unlockedNodes],
  })
  const r6 = (v: number) => Math.round(v * 1e6) / 1e6
  const setupOf = (sim: any) => [sim.blueTeam, sim.redTeam].map((team: any) => [...team.values()].map((e: any) =>
    [e.name, e.positionX, e.positionY, r6(e.hp), r6(e.maxHP), r6(e.atk), r6(e.def), r6(e.speDef), r6(e.ap), r6(e.speed),
      e.range, r6(e.critChance), r6(e.critPower), r6(e.shield), r6(e.pp), r6(e.dodge), [...e.items].sort().join(","),
      [...e.effects].sort().join(","), [...e.types].join(",")]))
  const register = Player.prototype.registerPlayedPokemons
  Player.prototype.registerPlayedPokemons = function (this: Player, ...args: unknown[]) {
    pending.set(this.id, { side: { ...captureSide(this), playerState: playerState(this) } as Side })
    return (register as any).apply(this, args)
  }
  const pveSide = (board: any): Side => {
    const units: Unit[] = []
    board.forEach((p: any, key: string) => units.push({
      id: key, name: p.name, x: p.positionX, y: p.positionY, stars: p.stars, items: [...p.items], types: [...p.types],
      skill: p.skill, passive: p.passive,
      stats: { hp: p.hp, maxHP: p.maxHP, atk: p.atk, def: p.def, speDef: p.speDef, speed: p.speed, range: p.range, maxPP: p.maxPP, ap: p.ap, luck: p.luck, critChance: p.critChance, critPower: p.critPower, shield: p.shield },
    }))
    return { name: "pve", units, items: [] }
  }
  // PvE boards are built inside initializeFightingPhase and handed straight to the
  // constructor, immediately followed by start(); remember the most recent one.
  let lastPveBoard: Side | undefined
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  const factory = require("../../.full-upstream/app/models/pokemon-factory").default
  const makePveBoard = factory.makePveBoard
  factory.makePveBoard = function (...args: unknown[]) {
    const board = makePveBoard.apply(this, args)
    lastPveBoard = pveSide(board)
    return board
  }
  let index = 0
  const start = Simulation.prototype.start
  Simulation.prototype.start = function (this: Simulation, ...args: unknown[]) {
    try {
      const blue = this.bluePlayer && pending.get(this.bluePlayer.id)
      const red = this.redPlayer ? pending.get(this.redPlayer.id) : undefined
      const room: any = this.room
      const pve = !this.redPlayer
      const n = index++
      const record = {
        id: `live-${process.pid}-${String(n).padStart(5, "0")}`,
        stage: this.stageLevel,
        // Derived, not drawn: calling Math.random here would perturb the lobby's own stream.
        seed: (process.pid * 7919 + n * 104729) % 2147483647,
        blue: blue && { ...blue.side, playerState: { ...(blue.side as any).playerState, team: this.bluePlayer!.team } },
        red: pve ? lastPveBoard : red && { ...red.side, playerState: { ...(red.side as any).playerState, team: this.redPlayer!.team } },
        pve,
        ghost: this.isGhostBattle,
        rule: room?.state?.specialGameRule || null,
        tickMs: 16,
        liveWeather: this.weather,
        // Entities as constructed (synergies, items, spawns, post-effects applied; start() not yet run).
        liveSetup: setupOf(this),
        mode: room?.state?.gameMode,
      }
      if (record.blue && record.red) {
        appendFileSync(file, JSON.stringify(record) + "\n")
        ;(this as any).captureId = record.id
      }
    } catch (error) {
      console.error("capture failed:", (error as Error).message)
    }
    return (start as any).apply(this, args)
  }
  // Live outcome (one random draw: the four fights of a round share the lobby RNG).
  for (const method of ["onFinish", "stop"] as const) {
    const original = Simulation.prototype[method]
    Simulation.prototype[method] = function (this: Simulation, ...args: unknown[]) {
      const result = (original as any).apply(this, args)
      const id = (this as any).captureId
      if (id && !(this as any).captureDone) {
        ;(this as any).captureDone = true
        const winner = this.winnerId === this.bluePlayer?.id ? "blue" : this.winnerId && this.winnerId === this.redPlayerId ? "red" : "draw"
        appendFileSync(file.replace("cases-", "outcomes-"), JSON.stringify({ id, winner, via: method }) + "\n")
      }
      return result
    }
  }
}

// eslint-disable-next-line @typescript-eslint/no-require-imports
require("../../full-match/self-play")
