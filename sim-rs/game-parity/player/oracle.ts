// Produce focused outputs by calling the pinned upstream models directly.
// Run with tsx --tsconfig tsconfig.full.json from the lab directory.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { gunzipSync } from "node:zlib"
import { webcrypto } from "node:crypto"
const lab = [resolve(__dirname, "../../.."), resolve(__dirname, "../../../..")].find(p => existsSync(join(p, ".upstream/app")))!
const req = (s: string) => require(join(lab, ".upstream/app", s))
const { getPokemonCustomFromAvatar } = req("utils/avatar")
const { Pkm, PkmIndex } = req("types/enum/Pokemon")
const { getPkmWithCustom } = req("models/colyseus-models/pokemon-customs")
const { default: Experience } = req("models/colyseus-models/experience-manager")
const { default: Synergies } = req("models/colyseus-models/synergies")
const { getWildChance } = req("core/synergies")
const { default: Player } = req("models/colyseus-models/player")
const { RegionDetails } = req("config/maps/regions")
const { Synergy } = req("types/enum/Synergy")
const traceDir = join(lab, "sim-rs/game-parity/data/traces")
const avatars = new Set(["", "9999/Happy", "0678/0000/0000/0002/Normal", "0521/0001/0001/Special3", "0019/0000/0001/Normal", "0669/0001/Sad", "1234/abcd/0000/0005/x"])
for (const file of readdirSync(traceDir).sort().slice(0, 3)) {
  const init = JSON.parse(gunzipSync(readFileSync(join(traceDir, file))).toString("utf8").split("\n", 2)[1])
  for (const p of Object.values<any>(init.state.players)) avatars.add(p.avatar)
}
let rng = 0, uuid = 0, seed = 12345
Math.random = () => {
  rng++
  let t = (seed += 0x6d2b79f5)
  t = Math.imul(t ^ (t >>> 15), t | 1)
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296
}
;(webcrypto as any).randomUUID = () => "u" + (++uuid).toString().padStart(5, "0")
;(globalThis.crypto as any).randomUUID = (webcrypto as any).randomUUID
const exp = new Experience()
const xp = [0, 1, 1, 2, 8, 17.5, 1, 60, 11, 101, 7].map(q => {
  const can = exp.canLevelUpWithXP(q), gained = exp.addExperience(q)
  return [q, can, gained, exp.level, exp.experience, exp.expNeeded]
})
const customs = [0,1,15,16,18,127,128,139,144,147,255].map(n => {
  const c = getPkmWithCustom(PkmIndex[Pkm.BULBASAUR], new Map([[PkmIndex[Pkm.BULBASAUR], n]]))
  return [n,c.shiny,c.emotion]
})
const synergies = Array.from({length: 12}, (_, row) => {
  const counts = Object.values(Synergy).map((t, i) => (i * row + 3 * row) % 12)
  const sy = new Synergies(new Map(Object.values(Synergy).map((t,i)=>[t, counts[i]])))
  const board = [{stars:1,positionY:0,types:new Set([Synergy.WILD])},{stars:3,positionY:1,types:new Set([Synergy.WILD])}]
  return {counts, active:sy.getActiveSynergies(), tiers:sy.getActiveSynergyTiers(),top:sy.getTopSynergies(),five:sy.getTopSynergies(5),
    chance:[0,1,4,8,10,55].map(stage => getWildChance({synergies:sy,board},stage))}
})
const regional = Object.keys(RegionDetails).map((map, i) => {
  const list: any[] = []
  Object.assign(list, {clear: () => { list.length = 0 }})
  const state = {stageLevel: i % 2 ? 30 : 4, additionalPokemons:i % 2 ? [Pkm.MEOWTH, Pkm.SANDSHREW] : []}
  const before = [rng,uuid]
  Player.prototype.updateRegionalPool.call({ map, regionalPokemons:list }, state, false)
  return {map, stage:state.stageLevel, additional:state.additionalPokemons, regional:[...list], draws:rng-before[0], ids:uuid-before[1]}
})
const player = {mulch:0,mulchCap:5,cellBattery:0,items:[],flowerPots:[1,1,2,3,2].map(stars=>({stars}))}
const econ = [1,2,3,4,8,10,23,52,30,100,205,250].map(amount => {
  Player.prototype.collectMulch.call(player,amount)
  Player.prototype.chargeCellBattery.call(player,amount)
  return {amount,mulch:player.mulch,cap:player.mulchCap,battery:player.cellBattery,items:[...player.items]}
})
writeFileSync(join(__dirname,"expected.json"), JSON.stringify({avatars:[...avatars].map(a => [a,getPokemonCustomFromAvatar(a)]),customs,xp,synergies,regional,econ}))
