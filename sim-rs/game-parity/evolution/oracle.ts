// Evaluate evolution conditions, targets and merged boards against the pinned upstream.
import { existsSync, writeFileSync } from "node:fs"
import { resolve, join } from "node:path"
import { webcrypto } from "node:crypto"
const lab = [resolve(__dirname, "../../.."), resolve(__dirname, "../../../..")].find(p => existsSync(join(p, ".upstream/app")))!
const req = (p: string) => require(join(lab, ".upstream/app", p))
const { Pkm } = req("types/enum/Pokemon")
const { Item } = req("types/enum/Item")
const { Synergy } = req("types/enum/Synergy")
const { PokemonClasses } = req("models/colyseus-models/pokemon")
const { default: Player } = req("models/colyseus-models/player")
const { default: factory } = req("models/pokemon-factory")
const { EvolutionManager: ev } = req("core/evolution-logic/evolution-manager")
let seed = 0, draws = 0, uuid = 0
Math.random = () => {
  draws++
  let t = (seed += 0x6d2b79f5)
  t = Math.imul(t ^ (t >>> 15), t | 1)
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296
}
;(webcrypto as any).randomUUID = () => "u" + (++uuid).toString().padStart(5, "0")
;(globalThis.crypto as any).randomUUID = (webcrypto as any).randomUUID
const newPlayer = () => new Player("p","p",0,0,"0001/Normal",false,1,new Map(),"","BASIC",{specialGameRule:null,lightX:3,lightY:2})
const p = newPlayer()
const targets: any[] = []
for (const pkm of Object.values<any>(Pkm)) {
  const unit = new PokemonClasses[pkm](pkm)
  if (!unit.evolutionRule.divergentEvolution) continue
  const inputs = unit.evolutionRule.type === "item" ? [null, ...unit.evolutionRule.itemsTriggeringEvolution] : [null]
  const megaFlags = unit.evolutionRule.type === "mega" || pkm === Pkm.GLALIE ? [false, true] : [false]
  for (const high of [false,true]) {
    p.regionalPokemons = high ? [...Object.values(Pkm)] : []
    p.map = "town"
    p.board.clear()
    p.board.set(unit.id,unit)
    unit.positionX = high ? 3 : 0
    unit.positionY = high ? 2 : 3
    unit.deathCount = high ? 7 : 1
    for (const [i,t] of Object.values<any>(Synergy).entries()) p.synergies.set(t, high ? i : 0)
    p.effects.clear()
    if(high) p.effects.add("MAX_ILLUMINATION")
    for (const item of inputs) for (const megaStoneUsed of megaFlags) {
      const evolution = ev.getEvolution(unit, p, { type: unit.evolutionRule.type, item: item ?? undefined, megaStoneUsed, stageLevel: 1 }) ?? Pkm.DEFAULT
      targets.push([pkm,high,item,evolution,megaStoneUsed])
    }
  }
}
const merges: any[] = []
for (const name of [Pkm.BULBASAUR,Pkm.POLIWHIRL,Pkm.KIRLIA,Pkm.BURMY_PLANT,Pkm.BERGMITE,Pkm.MAGIKARP]) {
  for (const variant of [0,1,2,3,4]) {
    if (variant >= 3 && name !== Pkm.BULBASAUR && name !== Pkm.KIRLIA) continue
    seed = 888+variant; draws = 0; uuid = 0
    const p = newPlayer()
    const units = []
    const n = name === Pkm.BURMY_PLANT && variant === 2 ? 1 : new PokemonClasses[name](name).evolutionRule.numberRequired
    for(let i=0;i<n;i++){
      const u = factory.createPokemonFromName(name,p)
      u.positionX=i%8;u.positionY=variant===0 ? 0 : i%3+1
      if(variant===1) {
        for(const it of [[Item.SHINY_CHARM,Item.MAGNET],[Item.UPGRADE,Item.SHINY_CHARM],[Item.SCOPE_LENS,Item.MAGNET]][i%3]) u.items.add(it)
        u.dishes.add(Item.SWEET_APPLE)
        u.atk+=i;u.maxHP+=i*2;u.stacks=3;u.supercharged=i===1
      }
      if(variant>=3) u.tm = ["RAGE","RETURN","DEFAULT"][i%3]
      if(variant===4 && i===1) { u.skill = "BLOOM_DOOM"; u.types.add(Synergy.STEEL); u.types.add(Synergy.STELLAR) }
      p.board.set(u.id,u); units.push(u)
    }
    if(name===Pkm.BURMY_PLANT && variant===2) units[0].evolutionRule.divergentEvolution=()=>Pkm.MOTHIM
    const before=[draws,uuid]
    const evolved=ev.evolve(units[0],p,{type:"count",stageLevel:1})
    merges.push({name,n,variant,skill:evolved.skill,tm:evolved.tm,maxPP:evolved.maxPP,types:[...evolved.types],draws:draws-before[0],ids:uuid-before[1],pkm:evolved.name,x:evolved.positionX,y:evolved.positionY,items:[...evolved.items],bench:[...p.items],dishes:[...evolved.dishes],atk:evolved.atk,maxHP:evolved.maxHP,stacks:evolved.stacks,supercharged:evolved.supercharged,shiny:evolved.shiny,titles:[...p.titles]})
  }
}
const megas: any[] = []
for (const name of Object.values<any>(Pkm)) {
  const proto = new PokemonClasses[name](name)
  if (proto.evolutionRule.type !== "mega") continue
  seed = 77; draws = 0; uuid = 0
  const p = newPlayer()
  for (const [i,t] of Object.values<any>(Synergy).entries()) p.synergies.set(t, i % 5)
  const u = factory.createPokemonFromName(name,p)
  u.positionX=2;u.positionY=2;u.items.add(Item.MAGNET);u.atk+=3;u.tm="RAGE"
  p.board.set(u.id,u)
  const before=[draws,uuid]
  const without = ev.canEvolve(u,p,{type:"mega",megaStoneUsed:false})
  const evolved = ev.tryEvolve(u,p,{type:"mega",megaStoneUsed:true})
  megas.push({name,without,pkm:evolved?.name ?? null,atk:evolved?.atk ?? null,maxHP:evolved?.maxHP ?? null,skill:evolved?.skill ?? null,items:evolved?[...evolved.items]:null,bench:[...p.items],board:[...p.board.values()].map(x=>x.name),draws:draws-before[0],ids:uuid-before[1]})
}
const hooks: any[] = []
for (const name of Object.values<any>(Pkm)) {
  const unit = new PokemonClasses[name](name)
  const base = PokemonClasses[Pkm.DEFAULT].prototype
  if (unit.onAcquired===base.onAcquired && unit.afterSell===base.afterSell) continue
  const p = newPlayer()
  p.map = "AmpPlains"
  const u = factory.createPokemonFromName(name,p)
  u.positionX=0;u.positionY=0
  for(const item of [Item.SIRUPY_APPLE,Item.AUSPICIOUS_ARMOR,Item.SCROLL_OF_DARKNESS]) {
    u.items.add(item);u.dishes.add(item)
  }
  p.board.set(u.id,u)
  for (const item of [Item.TEAL_MASK,Item.METEORITE,Item.MALICIOUS_ARMOR,Item.VANILLA_FLAVOR,Item.SCROLL_OF_WATERS]) p.items.push(item)
  for (const pot of p.flowerPots) pot.evolution=Pkm.DEFAULT
  const before=[draws,uuid]
  const snapshot=()=>({items:[...p.items],held:[...u.items],dishes:[...u.dishes],hp:u.hp,atk:u.atk,maxHP:u.maxHP,stacks:u.stacks,titles:[...p.titles],effects:[...p.effects],board:[...p.board.values()].map(x=>x.name),map:u.originalMap ?? null, draws:draws-before[0],ids:uuid-before[1]})
  u.onAcquired(p)
  const acquired=snapshot()
  p.board.delete(u.id)
  u.afterSell(p)
  hooks.push({name,acquired,sold:snapshot()})
}
writeFileSync(join(__dirname,"expected.json"), JSON.stringify({targets,merges,megas,hooks}))
