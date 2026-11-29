// Compare the native live-policy bridge to pinned upstream getters and self-play's PRNG.
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import ExperienceManager from "../../../.full-upstream/app/models/colyseus-models/experience-manager"
import { Pokemon } from "../../../.full-upstream/app/models/colyseus-models/pokemon"

const { GameHandle } = require(process.env.PAC_SIM_NODE ?? resolve(__dirname, "../../node/pac_sim.node"))
const { config, ready, commands, externalDraws, expectedView } = JSON.parse(readFileSync(0, "utf8"))
const game = new GameHandle(JSON.stringify(config))
const initial = JSON.parse(game.policyPatch())
assert.deepEqual(initial.state, ready.state.state)
assert.deepEqual(Object.keys(initial.players), Object.keys(ready.state.players))
assert.deepEqual(JSON.parse(game.policyPatch()), { players: {} })
let seed = config.seed
// port of full-match/self-play.ts:seeded
function draw() {
  seed = (seed + 0x6d2b79f5) | 0
  let n = Math.imul(seed ^ (seed >>> 15), 1 | seed)
  n ^= n + Math.imul(n ^ (n >>> 7), 61 | n)
  return ((n ^ (n >>> 14)) >>> 0) / 4294967296
}
for (let i = 0; i < ready.rng; i++) draw()
assert.equal(game.random(), draw())
assert.equal(game.random(), draw())
game.step(JSON.stringify({ t: "rng", n: 3 }))
for (let i = 0; i < 3; i++) draw()
const next = draw()
assert.equal(game.random(), next)
assert.equal(next, externalDraws.at(-1))
assert.equal(game.nextUuid(), "u" + String(ready.uuid + 1).padStart(5, "0"))
game.syncUuid(ready.uuid + 8)
for (const invalid of [ready.uuid, -1, 0.5, 2 ** 32]) assert.throws(() => game.syncUuid(invalid))
for (const cmd of commands) game.step(JSON.stringify(cmd))
const view = JSON.parse(game.policyObservation())
assert.deepEqual(view, expectedView)
assert.deepEqual(JSON.parse(game.policyState()), view.state)
assert.ok(game.nextTimerDelay() === null || game.nextTimerDelay() >= 0)
for (const [seat, player] of Object.entries<any>(view.players)) {
  assert.deepEqual(JSON.parse(game.policyObservation(seat)).players, { [seat]: player })
  for (const unit of Object.values<any>(player.board)) {
    const upstream = { ...unit, items: new Set(unit.items), dishes: new Set(unit.dishes) }
    const keys = ["final", "canBePlaced", "canBeCloned", "canEat", "hasEvolution", "doesCountForTeamSize"]
    for (const key of keys) delete upstream[key]
    Object.setPrototypeOf(upstream, Pokemon.prototype)
    for (const key of keys) assert.equal(unit[key], upstream[key], unit.name + "." + key)
  }
}
const updates = JSON.parse(game.policyPatch()).players
for (const [id, player] of Object.entries<any>(view.players)) {
  assert.deepEqual(updates[id].boardOrder, Object.keys(player.board))
  assert.deepEqual(updates[id].units, player.board)
}
assert.deepEqual(JSON.parse(game.policyPatch()), { players: {} })
const seat = Object.keys(view.players)[0]
const unit = Object.keys(view.players[seat].board)[0]
game.step(
  JSON.stringify({ t: "cmd", cmd: "OnSellPokemonCommand", player: seat, payload: { pokemonId: unit } }),
)
const sale = JSON.parse(game.policyPatch(seat))
assert.deepEqual(
  sale.players[seat].boardOrder,
  Object.keys(JSON.parse(game.policyObservation(seat)).players[seat].board),
)
assert.ok(!sale.players[seat].boardOrder.includes(unit))
assert.throws(() => game.policyObservation("missing"))
// External search streams resume in JavaScript at exactly the next draw, while the
// lobby stream advances only when a preparation policy intentionally delegates to it.
const isolated = new GameHandle(JSON.stringify(config))
const clock = JSON.parse(isolated.policyState())
const phaseKey = clock.stageLevel * 3 + clock.phase
const rngAtStart = JSON.parse(isolated.status()).rng
const consume = JSON.stringify({ t: "rng", n: 3 })
const jump = (seed: number) => (seed + Math.imul(3, 0x6d2b79f5)) | 0
const runScope = (scope: any) => JSON.parse(isolated.stepWithRandom(consume, JSON.stringify(scope))).stream
assert.equal(runScope({ kind: "seed", state: -37 }).state, jump(-37))
const future = 91
const branch = runScope({ kind: "phase", future, primary: null, states: {} })
assert.equal(branch.states[phaseKey], jump(future ^ Math.imul(phaseKey + 1, 0x9e3779b1)))
assert.equal(runScope(branch).states[phaseKey], jump(branch.states[phaseKey]))
assert.equal(JSON.parse(isolated.status()).rng, rngAtStart)
assert.deepEqual(runScope({ kind: "phase", future, primary: phaseKey, states: {} }).states, {})
assert.equal(JSON.parse(isolated.status()).rng, rngAtStart + 3)

const source = JSON.parse(isolated.policyObservation(seat)).players[seat]
const xp = new ExperienceManager()
Object.assign(xp, source.experienceManager)
xp.addExperience(xp.expNeeded - xp.experience)
xp.addExperience(5)
isolated.grant(seat, JSON.stringify({ life: 2, items: ["WATER_GEM"], level: true, gold: 4, rolls: 3, xp: 5 }))
const granted = JSON.parse(isolated.policyObservation(seat)).players[seat]
assert.equal(granted.money, source.money + 4)
assert.equal(granted.life, source.life + 2)
assert.equal(granted.shopFreeRolls, source.shopFreeRolls + 3)
assert.deepEqual(granted.items, [...source.items, "WATER_GEM"])
assert.equal(granted.experienceManager.level, xp.level)
assert.equal(granted.experienceManager.experience, xp.experience)
assert.equal(granted.gameStats.totalMoneyEarned, source.gameStats.totalMoneyEarned)
assert.throws(() => isolated.grant(seat, JSON.stringify({ life: 10, items: ["invalid"] })))
assert.deepEqual(JSON.parse(isolated.policyObservation(seat)).players[seat], granted)
console.log("Live policy getter, RNG, UUID, and seat projections match upstream")
