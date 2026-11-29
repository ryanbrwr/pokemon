import { webcrypto } from "node:crypto"
import Player from "../../../.upstream/app/models/colyseus-models/player"
import PokemonFactory from "../../../.upstream/app/models/pokemon-factory"
import { Pkm } from "../../../.upstream/app/types/enum/Pokemon"
import { GameMode } from "../../../.upstream/app/types/enum/Game"
let rng = 0, uuid = 0
Math.random = () => { rng++; return 0.37 }
;(webcrypto as any).randomUUID = () => "u" + String(++uuid).padStart(5, "0")
;(globalThis.crypto as any).randomUUID = (webcrypto as any).randomUUID
const state: any = { stageLevel: 10, gameMode: GameMode.RANKED, specialGameRule: null, lightX: 3, lightY: 2, players: new Map(), shop: { magnetPull: () => null, pickFish: () => null } }
const p = new Player("blue", "blue", 0, 0, "0129/Normal", false, 1, new Map(), "", "BASIC" as any, state)
console.log("player", rng, uuid)
const odd: Record<string, [number, number]> = {}
for (const name of Object.values(Pkm)) {
  rng = 0; uuid = 0
  try { PokemonFactory.createPokemonFromName(name as Pkm) } catch { continue }
  if (rng !== 0 || uuid !== 1) odd[name] = [rng, uuid]
}
console.log(JSON.stringify(odd))
