import assert from "node:assert/strict"
import { performance } from "node:perf_hooks"
import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import { ExpTable } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { PlayerChoice } from "../.full-upstream/app/models/colyseus-models/player-choice"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { coachDecision, coachMove, engineAdvice } from "./coach-decision"
import { askCodex } from "./coach.mjs"
import { activeRooms, TrainingRoom } from "./room"

function put(player: Player, name: Pkm, x: number, y: number) {
  const unit = PokemonFactory.createPokemonFromName(name, player)
  unit.positionX = x
  unit.positionY = y
  player.board.set(unit.id, unit)
  return unit
}

async function main() {
  const server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("training", TrainingRoom)
  await server.listen(0, "127.0.0.1")
  const added = await matchMaker.createRoom("training", { key: "coach-check", agents: false, headless: true })
  const room = activeRooms.get(added.roomId)!
  const player = room.state.players.get(room.humanId)!
  room.clock.clear()
  room.state.phase = GamePhaseState.PICK
  room.state.stageLevel = 22
  player.board.clear()
  player.items.splice(0)
  player.choices.splice(0)
  const emptyShop = () => player.shop.forEach((_, index) => { player.shop[index] = Pkm.DEFAULT })
  emptyShop()
  player.life = 72
  player.money = 59
  player.shopFreeRolls = 0
  player.experienceManager.level = 7
  player.experienceManager.experience = ExpTable[7] - 8
  player.experienceManager.expNeeded = ExpTable[7]
  const frontline = [Pkm.EMPOLEON, Pkm.TOTODILE, Pkm.POLIWRATH, Pkm.SWAMPERT]
  const backline = [Pkm.KINGDRA, Pkm.GLACEON, Pkm.DRIZZILE]
  frontline.forEach((name, x) => put(player, name, x + 1, 3))
  backline.forEach((name, x) => put(player, name, x + 1, 1))
  put(player, Pkm.TOTODILE, 0, 0)
  const bench = put(player, Pkm.GLALIE, 1, 0)
  player.updateSynergies()
  for (const enemy of room.opponents()) {
    enemy.board.clear()
    ;[Pkm.BASTIODON, Pkm.MACHAMP, Pkm.BLISSEY, Pkm.VENUSAUR, Pkm.GARDEVOIR, Pkm.CHARIZARD, Pkm.CHANDELURE]
      .forEach((name, x) => put(enemy, name, x, x < 3 ? 3 : 1))
    enemy.updateSynergies()
  }
  try {
    player.shop[0] = Pkm.TOTODILE
    assert.match(await coachMove(room, async () => { throw new Error("Guaranteed move should not call Codex") }), /^Buy Totodile.*upgrade/)
    emptyShop()

    const mid = coachDecision(room)
    assert("candidates" in mid)
    const level = mid.candidates.find(candidate => candidate.kind === "level" && candidate.move.includes("Glalie"))
    assert.match(level?.move ?? "", /^Spend 8g to reach level 8 and field Glalie/)
    const roll = mid.candidates.find(candidate => candidate.kind === "roll")
    assert.match(roll?.move ?? "", /Totodile/)
    assert(roll?.evidence?.odds)
    assert(mid.state.baselineAgainstVisibleBoards?.trials)
    assert(mid.state.eliteFinishReferences?.length)
    const roomRandom = Math.random
    const nativeAdvice = engineAdvice(room)
    assert.equal(nativeAdvice.move, level?.move)
    assert(nativeAdvice.reason)
    assert.deepEqual(engineAdvice(room), nativeAdvice)
    assert.equal(Math.random, roomRandom)
    assert.equal(await coachMove(room, async () => ({ choice: -1 })), await coachMove(room, async () => { throw new Error("test timeout") }))
    assert.equal(await coachMove(room, async () => ({ choice: mid.candidates.indexOf(level!) })), level?.move)
    console.log("Passed visible upgrade, exact XP cost and fieldable target, reserved roll budget with odds, combat pairs, elite references, and invalid-Codex fallback.")

    player.money = 0
    const broke = coachDecision(room)
    assert(!("candidates" in broke) || !broke.candidates.some(candidate => candidate.kind === "level" || candidate.kind === "roll"))
    player.money = 59
    player.experienceManager.experience = 0
    player.board.delete(bench.id)
    const unusable = coachDecision(room)
    assert(!("candidates" in unusable) || !unusable.candidates.some(candidate => candidate.kind === "level" && candidate.move.includes("Glalie")))

    player.items.push(Item.TWISTED_SPOON, Item.MYSTIC_WATER)
    const craft = coachDecision(room)
    assert("candidates" in craft && craft.candidates.some(candidate => /^Make Soul Dew and put it on /.test(candidate.move)))
    player.items.splice(0, player.items.length, Item.SOUL_DEW)
    const itemDecision = coachDecision(room)
    assert("candidates" in itemDecision)
    const equip = itemDecision.candidates.filter(candidate => candidate.kind === "equip")
    assert(equip.length > 0 && equip.every(candidate => candidate.move.startsWith("Put Soul Dew on ")))
    assert(equip.every(candidate => candidate.evidence?.combat))
    player.choices.push(new PlayerChoice({ type: "legendary", pokemons: [Pkm.KYOGRE, Pkm.GROUDON] }))
    const draft = coachDecision(room)
    assert("candidates" in draft)
    assert(draft.candidates.some(candidate => candidate.move === "Pick Kyogre."))
    assert(draft.candidates.some(candidate => candidate.move === "Pick Groudon."))
    const draftEvidence = draft.candidates.filter(candidate => candidate.kind === "draft")
      .map(candidate => candidate.evidence?.units as { roleFit?: { frontline: number; carry: number; support: number } }[] | undefined)
    assert(draftEvidence.every(units => units?.[0].roleFit && units[0].roleFit.carry > 0))
    if (process.argv.includes("--codex")) {
      for (const [label, decision] of [["Stage 22 economy", mid], ["Water legendary draft", draft]] as const) {
        assert(decision.candidates)
        const started = performance.now()
        const { choice } = await askCodex("coach", { ...decision.state, candidates: decision.candidates.map(({ fallback, ...candidate }, choice) => ({ choice, ...candidate })) })
        assert(Number.isInteger(choice) && decision.candidates[choice])
        console.log(`${label} · ${((performance.now() - started) / 1000).toFixed(1)}s · ${decision.candidates[choice].move}`)
      }
    }
    player.choices.clear()
    player.items.clear()
    room.state.stageLevel = 14
    player.money = 55
    put(player, Pkm.COSMOEM, 6, 1)
    put(player, Pkm.CHARMANDER, 2, 0)
    put(player, Pkm.CHARMANDER, 3, 0)
    const pve = coachDecision(room)
    assert("candidates" in pve)
    const cosmogRoll = pve.candidates.find(candidate => candidate.kind === "roll" &&
      Array.isArray(candidate.evidence?.targets) && candidate.evidence.targets.includes(Pkm.CHARMANDER))
    assert(cosmogRoll)
    assert.equal(cosmogRoll.evidence?.reserve, 50)
    room.state.stageLevel = 25
    player.life = 8
    player.money = 50
    player.experienceManager.level = 8
    player.experienceManager.experience = 14
    player.experienceManager.expNeeded = ExpTable[8]
    player.synergies.set(Synergy.AMORPHOUS, 4)
    player.shop[0] = Pkm.SHELLOS_WEST_SEA
    player.shopLocked = true
    const lastLife = coachDecision(room)
    assert("candidates" in lastLife)
    assert(lastLife.candidates.some(candidate => candidate.move === "Save your gold for level 9 and Shellos West Sea."))
    room.state.phase = GamePhaseState.FIGHT
    assert.equal(await coachMove(room), "Wait for the fight to finish.")
    console.log("Passed unaffordable level, Soul Dew crafting and combat alternatives, legendary draft, PvE bench evolution, last-life level timing, and wait during combat.")
  } finally {
    await room.disconnect()
    await server.gracefullyShutdown(false)
  }
}
void main().catch(error => {
  console.error(error)
  process.exitCode = 1
})
