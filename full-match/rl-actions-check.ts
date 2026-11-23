import assert from "node:assert/strict"
import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { PlayerChoice } from "../.full-upstream/app/models/colyseus-models/player-choice"
import { Wanderer } from "../.full-upstream/app/models/colyseus-models/wanderer"
import { WandererBehavior, WandererType } from "../.full-upstream/app/types/enum/Wanderer"
import { GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { EffectEnum } from "../.full-upstream/app/types/enum/Effect"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { activeRooms, TrainingRoom, townSteeringAction, type Action } from "./room"
import { actionFeatures, actorFor, blankLearner, boardObservation, expandEntityObservation, expandPolicyObservation, observation, rankOptions, reinforce, sumLearnerGradients, type Decision } from "./reinforcement"

async function main() {
  const server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("training", TrainingRoom)
  await server.listen(0, "127.0.0.1")
  const { roomId } = await matchMaker.createRoom("training", { key: "action-parity", agents: false, headless: true })
  const room = activeRooms.get(roomId)!
  room.setSimulationInterval()
  room.clock.clear()
  try {
    const player = room.state.players.get(room.humanId)!
    const actions = () => room.legalActions(player)
    const find = (criteria: Partial<Action>) => actions().find(action =>
      Object.entries(criteria).every(([key, value]) => action[key as keyof Action] === value))
    const apply = (criteria: Partial<Action>) => {
      const action = find(criteria)
      assert(action, JSON.stringify(criteria))
      return room.perform(action)
    }
    const add = (name: Pkm, x: number, y: number) => {
      const unit = PokemonFactory.createPokemonFromName(name, player)
      unit.positionX = x
      unit.positionY = y
      player.board.set(unit.id, unit)
      return unit
    }
    const putWanderer = (id: string, type: WandererType, pkm: Pkm) => {
      player.wanderers.set(id, new Wanderer({ id, pkm, shiny: false, type, behavior: WandererBehavior.RUN_THROUGH }))
    }

    assert.equal(room.state.phase, GamePhaseState.TOWN)
    const avatar = room.state.avatars.get(player.id)!
    const portalTarget = [...room.state.portals.values()][0]
    assert(portalTarget)
    assert(!find({ type: "steer" }))
    player.money = 30
    apply({ type: "reroll" })
    assert.equal(player.money, 29)
    avatar.timer = 0
    const steering = find({ type: "steer" })!
    const state = observation(room, player)
    const decisions: Decision[] = []
    const features = actionFeatures(room, player, [steering])
    const choice = actorFor(blankLearner(), () => 0.37, decisions)(state, features)
    assert(choice.steering?.every(Number.isFinite))
    const destination = townSteeringAction(avatar, choice.steering!)
    room.driveOpponents = () => {}
    room.perform(destination)
    room.tick(0)
    assert(Math.abs(avatar.targetX - destination.x!) < 1e-8)
    assert(Math.abs(avatar.targetY - destination.y!) < 1e-8)
    const offset = { x: 31.947, y: -22.069 }
    room.perform({ type: "steer", ...offset })
    room.tick(0)
    assert(Math.abs(avatar.targetX - avatar.x - offset.x) < 1e-8)
    assert(Math.abs(avatar.targetY - avatar.y - offset.y) < 1e-8)
    const episode = { place: 1, decisions }
    const singleUpdate = reinforce(blankLearner(), [episode])
    assert(singleUpdate.model.steering.every(row => row.some(value => value !== 0)))
    assert(Number.isFinite(decisions[0].logProbability))
    const zero = blankLearner()
    zero.encoder.forEach(row => row.fill(0))
    const controlled: Decision = {
      state: state.map((_, index) => Number(index === 0)),
      options: [{ kind: "steer" }], chosen: 0,
      steering: [1, 0], value: 0, logProbability: -0.5
    }
    const ppo = reinforce(zero, [{ place: 1, decisions: [controlled] }], 0.5, 3)
    assert.equal(ppo.model.updates, 1)
    assert(ppo.clipFraction > 0)
    assert(ppo.model.steering.every(row => row.every(Number.isFinite)))
    const prep = { ...controlled, state: controlled.state.slice(), stage: 12,
      options: [{ kind: "buy" as const }, { kind: "advance" as const }], steering: undefined }
    const entityModel = expandEntityObservation(zero)
    const entityDecision = { ...prep, options: [{ kind: "buy" as const, entities: [1] }, { kind: "buy" as const, entities: [0] }] }
    assert.deepEqual(rankOptions(entityModel, entityDecision.state, entityDecision.options),
      rankOptions(zero, entityDecision.state, entityDecision.options))
    const updatedEntity = reinforce(entityModel, [{ place: 1, decisions: [entityDecision] }]).model
    assert(rankOptions(updatedEntity, entityDecision.state, entityDecision.options)[0].prior > .5)
    const spendingChoices = [{ kind: "advance" as const }, { kind: "xp" as const, bias: 1 }]
    assert.equal(actorFor(zero, () => .2)(state, spendingChoices).index, 0)
    assert.equal(actorFor(zero, () => .2, undefined, undefined, true, 1, undefined, .5)(state, spendingChoices).index, 1)
    const preference = reinforce(zero, [{ place: 4, decisions: [{
      ...prep, options: spendingChoices, actorTarget: [1, 0],
    }] }]).model
    assert(rankOptions(preference, prep.state, spendingChoices).find(row => row.index === 0)!.prior >
      rankOptions(zero, prep.state, spendingChoices).find(row => row.index === 0)!.prior)
    assert.deepEqual(preference.critic, zero.critic)
    const labelled = [5, 9].map(stage => ({ ...prep, stage, value: .25 }))
    const earlyRollout = [{ place: 2, decisions: labelled }]
    assert.deepEqual(reinforce(zero, earlyRollout, .18, 1, 1, false, true, 0, 0, .8, 9).gradientBatch,
      reinforce(zero, earlyRollout, .18, 1, 1, false, true).gradientBatch)
    const lateRollout = [{ place: 2, decisions: labelled.map(decision => ({ ...decision, stage: 17 })) }]
    assert.deepEqual(reinforce(zero, lateRollout, .18, 1, 1, false, true, 0, 0, .8, 9).gradientBatch,
      reinforce(zero, lateRollout, .18, 1, 1, false, true, 0, 0, .8).gradientBatch)
    const outcome = (decision: Decision, round: number) => reinforce(zero,
      [{ place: 4, decisions: [decision], rounds: [[12, round]] }], 0.3, 1, 1, false, false, 0, .25).model
    const buyProbability = (model: ReturnType<typeof blankLearner>, decision: Decision) =>
      rankOptions(model, decision.state, decision.options).find(row => row.index === 0)!.prior
    assert(buyProbability(outcome(prep, 1), prep) > buyProbability(outcome(prep, -1), prep))
    const inFight = { ...prep, state: prep.state.slice() }
    inFight.state[16] = -1
    assert.deepEqual(outcome(inFight, 1), outcome(inFight, -1))

    const baseActor = blankLearner()
    baseActor.actor[3][state.length] = 0.5
    const expandedActor = expandPolicyObservation(baseActor)
    const board = boardObservation(room, player)
    assert.equal(board.length, 12)
    assert(board.every(Number.isFinite))
    const boardSignal = board.map((value, index) => index === 0 ? 0.5 : value)
    assert.deepEqual(rankOptions(expandedActor, state, prep.options, boardSignal), rankOptions(baseActor, state, prep.options))
    const expandedGradient = reinforce(expandedActor,
      [{ place: 1, decisions: [{ ...prep, criticInput: boardSignal }] }], .18, 1, 1, false, true).gradientBatch!.gradient
    assert.equal(expandedGradient.encoder[0].length, 30)
    assert.notEqual(expandedGradient.encoder[0][18], 0)
    assert.equal(sumLearnerGradients([expandedGradient, expandedGradient]).encoder[0][18],
      2 * expandedGradient.encoder[0][18])

    for (let tick = 0; tick < 120 && !avatar.portalId; tick++) {
      apply({ type: "town", x: portalTarget.x, y: portalTarget.y })
      room.tick(16)
    }
    const claimedPortal = room.state.portals.get(avatar.portalId)
    assert(claimedPortal)
    assert.equal(claimedPortal.avatarId, player.id)
    assert(!find({ type: "steer" }))
    room.miniGame.stop(room.state)
    assert.equal(player.map, claimedPortal.map)

    room.state.stageLevel = 4
    room.state.gameLoaded = false
    room.startGame()
    room.setSimulationInterval()
    const itemAvatar = room.state.avatars.get(player.id)!
    const itemTarget = [...room.state.floatingItems.values()][0]
    assert(itemTarget)
    itemAvatar.timer = 0
    player.money = 70
    for (let tick = 0; tick < 120 && !itemAvatar.itemId; tick++) {
      apply({ type: "town", x: itemTarget.x, y: itemTarget.y })
      room.tick(16)
    }
    const floating = room.state.floatingItems.get(itemAvatar.itemId)
    assert(floating)
    assert.equal(floating.avatarId, player.id)
    room.miniGame.stop(room.state)
    if (floating.name === Item.EGG_FOR_SELL) {
      assert(player.board.size > 0)
      player.board.clear()
    } else assert(player.items.includes(floating.name))

    room.state.stageLevel = 19
    room.state.phase = GamePhaseState.PICK
    player.choices.splice(0, player.choices.length)
    const front = add(Pkm.BULBASAUR, 0, 2)
    const bench = add(Pkm.CHIKORITA, 0, 0)
    apply({ type: "move", id: front.id, x: 5, y: 2 })
    assert.deepEqual([front.positionX, front.positionY], [5, 2])
    player.items.push(Item.TRASH)
    apply({ type: "equip", item: Item.TRASH, x: 5, y: 2 })
    assert(front.items.has(Item.TRASH))
    apply({ type: "switch", id: front.id })
    assert(!front.items.has(Item.TRASH))
    assert(player.items.includes(Item.TRASH))
    assert.equal(front.positionY, 0)
    apply({ type: "move", id: bench.id, x: 6, y: 3 })
    assert.deepEqual([bench.positionX, bench.positionY], [6, 3])
    apply({ type: "move", id: front.id, x: 6, y: 3 })
    assert.deepEqual([front.positionX, front.positionY, bench.positionY], [6, 3, 0])

    player.shop[0] = Pkm.SQUIRTLE
    const beforeBuy = player.money
    apply({ type: "buy", index: 0 })
    const squirtle = [...player.board.values()].find(unit => unit.name === Pkm.SQUIRTLE)!
    assert(squirtle)
    assert(player.money < beforeBuy)
    assert.equal(player.shop[0], Pkm.DEFAULT)
    apply({ type: "lock" })
    assert(player.shopLocked)
    player.shop[0] = Pkm.CYNDAQUIL
    apply({ type: "remove", index: 0 })
    assert.equal(player.shop[0], Pkm.DEFAULT)

    const legendary = new PlayerChoice({ type: "legendary", pokemons: [Pkm.LUGIA, Pkm.HO_OH] })
    const itemChoice = new PlayerChoice({ type: "item", items: [Item.RARE_CANDY] })
    player.choices.push(legendary, itemChoice)
    const temporary: ReturnType<typeof add>[] = []
    for (let x = 0; x < 8; x++) if (!player.getPokemonAt(x, 0)) temporary.push(add(Pkm.PIDGEY, x, 0))
    assert(!find({ type: "choice", id: legendary.id }))
    assert(!find({ type: "choice", id: itemChoice.id }))
    for (const unit of temporary) player.board.delete(unit.id)
    apply({ type: "choice", id: legendary.id, index: 0 })
    assert([...player.board.values()].some(unit => unit.name === Pkm.LUGIA))
    apply({ type: "choice", id: itemChoice.id, index: 0 })
    assert(player.items.includes(Item.RARE_CANDY))

    player.items.push(Item.TWISTED_SPOON, Item.MYSTIC_WATER, Item.RECYCLE_TICKET, Item.EXCHANGE_TICKET)
    apply({ type: "combine", item: Item.TWISTED_SPOON, other: Item.MYSTIC_WATER })
    assert(player.items.includes(Item.SOUL_DEW))
    apply({ type: "combine", item: Item.RECYCLE_TICKET, other: Item.SOUL_DEW })
    assert(!player.items.includes(Item.SOUL_DEW))
    assert(player.items.includes(Item.MYSTIC_WATER))
    apply({ type: "equip", item: Item.TWISTED_SPOON, x: 6, y: 3 })
    apply({ type: "equip", item: Item.MYSTIC_WATER, x: 6, y: 3 })
    assert(front.items.has(Item.SOUL_DEW))
    player.items.push(Item.RECYCLE_TICKET, Item.TWISTED_SPOON)
    apply({ type: "equip", item: Item.RECYCLE_TICKET, x: 6, y: 3 })
    assert(!front.items.has(Item.SOUL_DEW))
    assert(!find({ type: "equip", item: Item.EXCHANGE_TICKET }))
    apply({ type: "combine", item: Item.EXCHANGE_TICKET, other: Item.TWISTED_SPOON })
    assert(!player.items.includes(Item.EXCHANGE_TICKET))

    const rotom = add(Pkm.ROTOM, 7, 2)
    player.items.push(Item.ROTOM_CATALOG, Item.BRONZE_DOJO_TICKET)
    assert(!find({ type: "equip", item: Item.ROTOM_CATALOG, x: 6, y: 3 }))
    apply({ type: "equip", item: Item.ROTOM_CATALOG, x: rotom.positionX, y: rotom.positionY })
    assert.equal(player.getPokemonAt(7, 2)?.name, Pkm.ROTOM_HEAT)
    apply({ type: "equip", item: Item.BRONZE_DOJO_TICKET, x: 7, y: 2 })
    assert.equal(player.getPokemonAt(7, 2)?.name, Pkm.SUBSTITUTE)

    player.synergies.set(Synergy.GRASS, 8)
    player.effects.add(EffectEnum.COTTONWEED)
    player.berryTreesStages[0] = 0
    player.items.push(Item.RICH_MULCH, Item.RICH_MULCH, Item.WANTED_NOTICE)
    assert(!find({ type: "berry", index: 0 }))
    apply({ type: "equip", item: Item.RICH_MULCH, index: 0, zone: "berry-tree-zone" })
    apply({ type: "berry", index: 0 })
    assert.equal(player.berryTreesStages[0], 0)
    const plant = player.flowerPots[0]
    apply({ type: "equip", item: Item.RICH_MULCH, index: 0, zone: "flower-pot-zone" })
    assert.equal(player.flowerPots[0].name, plant.evolution)
    putWanderer("outlaw", WandererType.OUTLAW, Pkm.PERSIAN)
    putWanderer("wild", WandererType.CATCHABLE, Pkm.PIDGEY)
    const beforeCatch = player.money
    await apply({ type: "catch", id: "outlaw" })
    assert(player.money > beforeCatch)
    await apply({ type: "catch", id: "wild" })
    assert([...player.board.values()].some(unit => unit.name === Pkm.PIDGEY))

    const ditto = add(Pkm.DITTO, 6, 0)
    apply({ type: "move", id: ditto.id, x: 6, y: 3 })
    assert(!player.board.has(ditto.id))
    assert([...player.board.values()].filter(unit => unit.name === Pkm.BULBASAUR).length >= 2)
    const meltan = add(Pkm.MELTAN, 5, 0)
    const melmetal = add(Pkm.MELMETAL, 4, 3)
    const beforeMerge = melmetal.maxHP
    apply({ type: "move", id: meltan.id, x: 4, y: 3 })
    assert(!player.board.has(meltan.id))
    assert.equal(melmetal.maxHP, beforeMerge + 50)

    room.state.phase = GamePhaseState.FIGHT
    assert(!find({ type: "move", id: front.id }))
    assert(!find({ type: "sell", id: front.id }))
    assert(!find({ type: "switch" }))
    assert(!find({ type: "equip", x: 6, y: 3 }))
    const beforeXp = player.money
    apply({ type: "xp" })
    assert(player.money < beforeXp)
    apply({ type: "move", id: squirtle.id, x: 7, y: 0 })
    assert.equal(squirtle.positionX, 7)
    apply({ type: "equip", item: Item.MYSTIC_WATER, x: 7, y: 0 })
    assert(squirtle.items.has(Item.MYSTIC_WATER))
    apply({ type: "sell", id: squirtle.id })
    assert(!player.board.has(squirtle.id))

    console.log("Passed native solo action checks across prep, combat and carousel.")
  } finally {
    await room.disconnect()
    await server.gracefullyShutdown(false)
  }
}

void main().catch(error => { console.error(error); process.exitCode = 1 })
