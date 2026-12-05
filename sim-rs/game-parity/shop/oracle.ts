// Rebuild with .full-upstream/node_modules/.bin/tsx --tsconfig tsconfig.full.json <path to oracle.ts>.
import { existsSync, readFileSync, writeFileSync } from "node:fs"
import { resolve, join } from "node:path"
import { gunzipSync } from "node:zlib"
const root = ["../../..", "../../../.."].map(rel => resolve(__dirname,rel)).find(p => existsSync(join(p,".upstream/app")))!
const req = (p: string) => require(join(root, ".upstream/app", p))
const { default: Shop, getSellPrice, getBuyPrice } = req("models/shop")
const { Pkm } = req("types/enum/Pokemon")
const { PokemonClasses } = req("models/colyseus-models/pokemon")
const { Synergy } = req("types/enum/Synergy")
const { assignUniquePropositions } = req("core/pools")
const trace = "1911000000-ccciciii.trace.jsonl.gz"
const initial = JSON.parse(gunzipSync(readFileSync(join(root,"sim-rs/game-parity/data/traces",trace))).toString().split("\n",2)[1]).state
const prices = Object.fromEntries(Object.values<string>(Pkm).filter(p => PokemonClasses[p]).map(name => {
  const unit = new PokemonClasses[name](name)
  const sell = getSellPrice(unit)
  unit.items.add("RARE_CANDY")
  unit.shiny = true
  return [name,[getBuyPrice(name),sell,getSellPrice(unit),getSellPrice(unit,"FREE_MARKET")]]
}))
const samples = []
for (let i = 0; i < 18; i++) {
  const seed = 1911000000 + i
  let state = seed, calls = 0, uuid = 0
  Math.random = () => {
    calls++
    state = (state + 0x6d2b79f5) | 0
    let n = Math.imul(state ^ state >>> 15, 1 | state)
    n ^= n + Math.imul(n ^ n >>> 7, 61 | n)
    return ((n ^ n >>> 14) >>> 0) / 4294967296
  }
  globalThis.crypto.randomUUID = () => ("u" + String(++uuid).padStart(5,"0")) as any
  const shop = new Shop()
  const real = initial.players[i % 8 === 0 ? "local-player" : "seat-" + ((i % 8)-1)]
  const player = {
    map: i % 2 === 0 ? real.map : ["CraggyCoast","CrystalCrossing","DarkIceMountain"][i%3], board: new Map(), effects: new Set(), synergies: new Map(Object.entries(real.synergies)),
    experienceManager: {level: 2}, gameStats: {rerollCount: 0, rerollCountSinceLastDitto: 0},
    regionalPokemons: ["ALOLAN_RATTATA"], commonRegionalPool: [], uncommonRegionalPool: [], rareRegionalPool: [], epicRegionalPool: [], ultraRegionalPool: [],
    shop: [...real.shop], items: [], choices: [], getFinalizedLines: () => new Set(),
    flowerPotsSpawnOrder: ["PINK"], unownReminiscences: 0, shopsSinceLastUnownShop: 0, shopLocked: false, shopFreeRolls: 0
  }
  const game = {stageLevel: 6, additionalPokemons: [], specialGameRule: null}
  const operations: any[] = []
  const record = (result?: unknown) => operations.push({result, calls, uuid})
  shop.addRegionalPokemon("ALOLAN_RATTATA",player)
  shop.addAdditionalPokemon("PLUSLE_MINUN", game)
  shop.addAdditionalPokemon("PLUSLE_MINUN", game)
  shop.releasePokemon("ALOLAN_RATICATE",player,game)
  shop.assignShop(player,true,game)
  record([...player.shop])
  shop.assignSootheBellShop(player,game,["WATER"])
  record([...player.shop])
  player.shop[1] = "DEFAULT"
  player.shop[4] = "MAGIKARP"
  shop.refillShop(player,game,["ELECTRIC"])
  record([...player.shop])
  for (const rarity of ["HATCH","UNIQUE","LEGENDARY"]) record(shop.pickSpecialPokemon(rarity))
  for (const rod of ["OLD_ROD","GOOD_ROD","SUPER_ROD"]) record(shop.pickFish(player,rod,game))
  record(shop.magnetPull({ap: 70, luck: 10}, player, game))
  for (const stage of [0,10,20]) {
    game.stageLevel = stage
    assignUniquePropositions(player,["FIRE","WATER","ELECTRIC","FLYING","GROUND","DARK","ICE"])
    const choice = player.choices.at(-1) as any
    record({id:choice.id, kind:choice.type, items:Array.from(choice.items), pokemons:Array.from(choice.pokemons)})
  }
  // Serialize consecutive runs to capture every remaining element and its index compactly.
  const runs = (list: string[]) => list.reduce((runs: [string,number][], p) => {
     if (runs.at(-1)?.[0] === p) runs.at(-1)![1]++
     else runs.push([p,1])
     return runs
  },[])
  samples.push({seed, map:player.map, shop:real.shop, operations,
    pools:["common","uncommon","rare","epic","ultra"].map(key=>runs(shop[key+"Pool"])),
    regional:["common","uncommon","rare","epic","ultra"].map(key=>runs((player as any)[key+"RegionalPool"])),
    additional:game.additionalPokemons })
}
writeFileSync(join(__dirname,"expected.json"),JSON.stringify({source:trace,prices,samples}))
