// Preparation fixtures for src/policy/oracle_tests.rs (capture_preparations): the upstream TrainingRoom
// commands driven by full-match/agent.ts playPrep for the published policies, from the same setup as
// the Rust test (Math.random = seeded(n + 47) for the shop and player constructors, single player, PICK
// phase, fixture board/shop/items/economy, then uuid counter 1000 and Math.random = seeded(23700 + n)).
//
// Build + run (from the lab root):
//   node sim-rs/tools/bundle.mjs sim-rs/game-parity/prep/oracle.ts sim-rs/game-parity/.build/prep-oracle.cjs
//   NODE_PATH=$PWD/.full-upstream/node_modules node sim-rs/game-parity/.build/prep-oracle.cjs <inputs.json> <out.json>
// <inputs.json> is a JSON array of fixtures (the `expected` field is ignored and rewritten); the
// output is what PAC_PREP_ORACLE / the FIXTURES literal of oracle_tests.rs expect.
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { Server, matchMaker } from "colyseus"
import { WebSocketTransport } from "@colyseus/ws-transport"
import Player from "../../../.full-upstream/app/models/colyseus-models/player"
import Shop from "../../../.full-upstream/app/models/shop"
import PokemonFactory from "../../../.full-upstream/app/models/pokemon-factory"
import { GamePhaseState } from "../../../.full-upstream/app/types/enum/Game"
import { Role } from "../../../.full-upstream/app/types"
import { activeRooms, TrainingRoom } from "../../../full-match/room"
import { playPrep } from "../../../full-match/agent"
import { readPolicy } from "../../../full-match/policy"
import { installHarness, rng, uuid, seeded } from "../common"

installHarness()
const lab = join(__dirname, "../../..")
const [input, output] = process.argv.slice(2)
const fixtures = JSON.parse(readFileSync(input, "utf8"))
const policies = [1, 0].map(odd => readPolicy(join(lab, "full-match/benchmark", odd ? "craft-v6.json" : "craft-v5.json")))

async function main() {
  const server = new Server({ transport: new WebSocketTransport(), greet: false })
  server.define("prep-oracle", TrainingRoom)
  await server.listen(0, "127.0.0.1")
  const out: unknown[] = []
  for (const f of fixtures) {
    const n: number = f.n
    const { roomId } = await matchMaker.createRoom("prep-oracle", { key: "prep-" + n, agents: false, headless: false })
    const room = activeRooms.get(roomId)! as any
    const state = room.state
    state.players.clear()
    state.phase = GamePhaseState.PICK
    state.lightX = 3
    state.lightY = 2
    state.stageLevel = f.stage
    // Game::blank(n + 47): the lobby stream the player constructor draws from
    Math.random = seeded(n + 47)
    uuid.n = 0
    state.shop = new Shop()
    const p = new Player("player", "player", 0, 0, "0129/Normal", false, 1, new Map(), "", Role.BASIC, state)
    state.players.set(p.id, p)
    for (const u of f.initial) {
      const unit = PokemonFactory.createPokemonFromName(u.name)
      unit.id = u.id
      unit.positionX = u.x
      unit.positionY = u.y
      p.board.set(unit.id, unit)
    }
    p.boardSize = state.stageLevel < 8 ? 2 : 4
    p.updateSynergies()
    p.shop.splice(0, p.shop.length, ...f.shop)
    p.items.push(...f.items)
    p.money = f.money
    p.life = f.life
    p.experienceManager.level = f.level
    uuid.n = 1000
    Math.random = seeded(23700 + n)
    const stream = rng.current
    const policy = f.policy ?? policies[n % 2 === 1 ? 0 : 1]
    playPrep(room, p, structuredClone(f.plan), policy)
    const board = [...p.board.values()].map(u => ({ name: u.name, id: u.id, x: u.positionX, y: u.positionY, items: [...u.items], stars: u.stars }))
    const expected = { board, shop: [...p.shop], items: [...p.items], money: p.money, level: p.experienceManager.level,
      xp: p.experienceManager.experience, rng: stream.n, uuid: uuid.n }
    out.push({ ...f, expected })
    await room.disconnect()
  }
  writeFileSync(output, JSON.stringify(out))
  process.exit(0)
}
main().catch(e => { console.error(e); process.exit(1) })
