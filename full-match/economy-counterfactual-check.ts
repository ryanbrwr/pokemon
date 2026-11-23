import assert from "node:assert/strict"
import { performance } from "node:perf_hooks"
import { Server, matchMaker } from "../.full-upstream/node_modules/colyseus"
import { WebSocketTransport } from "../.full-upstream/node_modules/@colyseus/ws-transport"
import { ExpTable } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { captureSide } from "../replays"
import { searchEconomy } from "./economy-counterfactual"
import { activeRooms, TrainingRoom } from "./room"

function place(player: Player, species: Pkm, x: number, y: number) {
  const unit = PokemonFactory.createPokemonFromName(species, player)
  unit.positionX = x
  unit.positionY = y
  player.board.set(unit.id, unit)
  return unit
}

async function main() {
  const server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("training", TrainingRoom)
  await server.listen(0, "127.0.0.1")
  const meta = await matchMaker.createRoom("training", { key: "economy-counterfactual-check", agents: false, headless: true })
  const room = activeRooms.get(meta.roomId)!
  try {
    room.clock.clear()
    room.state.stageLevel = 22
    const player = room.state.players.get(room.humanId)!
    const owned = [Pkm.MACHAMP, Pkm.BASTIODON, Pkm.FERALIGATR, Pkm.GARDEVOIR, Pkm.CHANDELURE, Pkm.KYOGRE]
    player.board.clear()
    owned.forEach((unit, index) => place(player, unit, index, index < 3 ? 3 : 1))
    const bench = place(player, Pkm.VENUSAUR, 0, 0)
    player.updateSynergies()
    player.money = 60
    player.life = 75
    player.experienceManager.level = 6
    player.experienceManager.experience = ExpTable[6] - 4
    player.shopFreeRolls = 0
    player.shop.forEach((_, index) => { player.shop[index] = Pkm.DEFAULT })
    for (const opponent of room.opponents()) {
      opponent.board.clear()
      ;[Pkm.CATERPIE, Pkm.WEEDLE, Pkm.MAGIKARP, Pkm.PIDGEY, Pkm.PICHU, Pkm.RATTATA].forEach(
        (unit, index) => place(opponent, unit, index, index < 3 ? 3 : 1)
      )
      opponent.updateSynergies()
    }
    const options = { reserve: 50, rollBudget: 0, pairs: new Set<Pkm>() }
    const before = { board: captureSide(player), cash: player.money, shop: [...player.shop], xp: player.experienceManager.experience }
    const originalRandom = Math.random
    const time = performance.now()
    assert.deepEqual(searchEconomy(room, player, options), { action: "hold" }, "Dominant board should keep gold")
    assert.equal(Math.random, originalRandom)
    assert.deepEqual({ board: captureSide(player), cash: player.money, shop: [...player.shop], xp: player.experienceManager.experience }, before)
    console.log("Safe hold and live room purity passed in", Math.round(performance.now() - time), "ms")

    player.board.delete(bench.id)
    assert.equal(searchEconomy(room, player, options), undefined, "No level call without a usable bench unit")
    player.life = 9
    player.money = 16
    for (const enemy of room.opponents()) {
      enemy.board.clear()
      owned.forEach((name, index) => place(enemy, name, index, index < 3 ? 3 : 1))
      enemy.updateSynergies()
    }
    player.board.clear()
    ;[Pkm.CHARMANDER, Pkm.CROCONAW, Pkm.CACTURNE, Pkm.STEELIX, Pkm.DUSCLOPS, Pkm.GARDEVOIR].forEach(
      (name, index) => place(player, name, index, index < 3 ? 3 : 1)
    )
    place(player, Pkm.CHARMANDER, 0, 0)
    const carry = place(player, Pkm.MEWTWO, 1, 0)
    carry.items.add(Item.SOUL_DEW)
    player.shop[1] = Pkm.CHARMANDER
    player.shop[2] = Pkm.BLISSEY
    player.updateSynergies()
    const testOptions = { reserve: 0, rollBudget: 4, pairs: new Set([Pkm.CHARMANDER]) }
    const start = performance.now()
    const first = searchEconomy(room, player, testOptions)
    const slowerTrial = performance.now() - start
    assert.deepEqual(first, searchEconomy(room, player, testOptions), "Identical state should choose the same move")
    if (first?.action === "shop") assert.equal(player.shop[first.buyIndex], first.pokemon)
    else if (first?.action === "level") assert.equal(first.xpPurchases, 1)
    else if (first?.action === "roll") assert(first.rollBudget > 0 && first.rollBudget <= 4)
    console.log("Four-roll contested spot returned", first, "in", Math.round(slowerTrial), "ms")
    room.state.stageLevel = 14
    assert.equal(searchEconomy(room, player, testOptions), undefined, "PvE does not use player-opponent combat evidence")
  } finally {
    await room.disconnect()
    await server.gracefullyShutdown(false)
  }
}
void main().catch((error: unknown) => { console.error(error); process.exitCode = 1 })
