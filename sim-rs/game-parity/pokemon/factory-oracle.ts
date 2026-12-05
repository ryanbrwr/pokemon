// Pinned factory and region overrides. The fixture hashes ordered base fields to compare every species compactly.
import { existsSync, writeFileSync } from "node:fs"
import { createHash } from "node:crypto"
import { join,resolve } from "node:path"
const root = ["../../..","../../../.."].map(rel=>resolve(__dirname,rel)).find(p=>existsSync(join(p,".upstream/app")))!
const req = (path:string)=>require(join(root,".upstream/app",path))
const { default:factory }=req("models/pokemon-factory")
const { PokemonClasses }=req("models/colyseus-models/pokemon")
const { Pkm }=req("types/enum/Pokemon")
const { Synergy }=req("types/enum/Synergy")
const { getAltFormForPlayer }=req("core/alt-form-logic")
let uuid=0
globalThis.crypto.randomUUID=()=>("u"+String(++uuid).padStart(5,"0")) as any
const result:Record<string,unknown>={}
for(const name of Object.values<string>(Pkm)){
 const p=factory.createPokemonFromName(name,{shiny:true,emotion:"Happy"})
 const fields=[p.name,Array.from(p.types).join(","),p.rarity,p.index,p.evolution,p.speed,p.def,p.speDef,p.atk,p.hp,p.maxHP,p.pp,p.maxPP,p.ap,p.luck,p.skill,p.passive,Array.from(p.items).join(","),p.shiny,p.emotion,p.action,p.stacks,p.stacksRequired,p.evolutionRule.type,p.additional,p.regional,p.canHoldItems,p.baseSkill,p.baseMaxPP,p.positionX,p.positionY,Array.from(p.evolutions).join(","),p.stars,p.range,p.shield,p.critChance,p.critPower,p.dodge]
 const digest=createHash("sha1").update(fields.join("|")).digest("hex")
 const region=[]
 for(const [map,state] of [["town",undefined],["CraggyCoast",{additionalPokemons:[]}],["DarkIceMountain",{additionalPokemons:Object.values(Pkm)}]] as const){
   const n=uuid
   region.push([p.isInRegion(map,state),uuid-n])
 }
 const synergies=new Map<string,number>(Object.values<string>(Synergy).map(s=>[s,s==="WATER"||s==="FIRE"?3:0]))
 const alt=getAltFormForPlayer(name,{flowerPotsSpawnOrder:["WHITE"],synergies:Object.assign(synergies,{toMap:()=>synergies})})
 result[name]=[digest,region,alt]
}
writeFileSync(join(__dirname,"factory.json"),JSON.stringify(result))
