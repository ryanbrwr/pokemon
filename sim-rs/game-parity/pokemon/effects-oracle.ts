// Differential game-time effect fixtures. Drive pinned effect instances in their room order.
import {existsSync,writeFileSync} from "node:fs"
import {join,resolve} from "node:path"
import {createHash} from "node:crypto"
const root=["../../..","../../../.."].map(r=>resolve(__dirname,r)).find(p=>existsSync(join(p,".upstream/app")))!
const req=(p:string)=>require(join(root,".upstream/app",p))
const Factory=req("models/pokemon-factory").default
const Player=req("models/colyseus-models/player").default
const Synergies=req("models/colyseus-models/synergies").default
const {Item}=req("types/enum/Item")
const {ItemEffects}=req("core/effects/items")
const {PassiveEffects}=req("core/effects/passives")
const {SynergyEffects}=req("core/effects/synergies")
const {OnItemDroppedEffect,OnStageStartEffect,OnChangePositionEffect,OnSpotlightChangeEffect,OnEvolutionEffect,OnGroundDiggingEffect}=req("core/effects/effect")
let calls=0,uid=0,state=0
globalThis.crypto.randomUUID=()=>("u"+String(++uid).padStart(5,"0")) as any
Math.random=()=>{
  calls++;state=(state+0x6d2b79f5)|0;let v=Math.imul(state^state>>>15,1|state);v^=v+Math.imul(v^v>>>7,61|v);return((v^v>>>14)>>>0)/4294967296
}
function environment(seed:number, name:string){
  const stateModel:any={specialGameRule:null,lightX:3,lightY:2,stageLevel:6}
  const player=new Player("player","player",0,0,"0129/Normal",false,1,new Map(),"","BASIC",stateModel)
  const p=Factory.createPokemonFromName(name)
  p.positionX=3;p.positionY=1
  player.board.set(p.id,p)
  player.life=95;player.tms=["TM_RAGE"]
  calls=0;uid=0;state=seed
  let now=0
  const timers:{at:number, callback:()=>unknown}[]=[]
  const clock={setTimeout(callback:()=>unknown,delay:number){timers.push({at:now+delay,callback})}}
  const room={state:stateModel,clock,broadcast(){}}
  const advance=(ms:number)=>{
    now+=ms
    for(let i=timers.length-1;i>=0;i--)if(timers[i].at<=now){const [t]=timers.splice(i,1);t.callback()}
  }
  return {p,player,room,advance}
}
const digest=(fields:unknown[])=>createHash("sha1").update(fields.join("|")).digest("hex")
const arr=(x:any)=>Array.from(x).join(",")
function view(player:any,p:any,result:boolean){
 return digest([result,calls,uid,p.name,p.hp,p.maxHP,p.atk,p.def,p.speed,p.ap,p.stacks,p.range,p.skill,p.tm,p.maxPP,p.supercharged,p.action,arr(p.items),arr(p.dishes),arr(player.items),arr(player.tms),player.life,arr(player.titles)])
}
const excluded=["RARE_CANDY","SOOTHE_BELL","LAPRAS_PASSPORT","BRONZE_DOJO_TICKET","SILVER_DOJO_TICKET","GOLD_DOJO_TICKET"]
const drops=[]
for(const name of ["CHARIZARD","PACHIRISU","TRUBBISH","TYPE_NULL","MILCERY","KUBFU","CHARCADET","MACHOP"]){
 const results=[]
 for(const item of Object.values<string>(Item)){
  if(excluded.includes(item))continue
  const {p,player,room}=environment(123,name)
  player.items.splice(0,player.items.length);player.items.push(item)
  player.tms.splice(0,player.tms.length,"TM_RAGE")
  let allowed=true
  const callbacks=[...(ItemEffects[item]??[]),...(PassiveEffects[p.passive]??[])].filter(e=>e instanceof OnItemDroppedEffect)
  for(const f of callbacks)if(!f.apply({pokemon:p,player,item,room}))allowed=false
  results.push([item,view(player,p,!allowed)])
 }
 drops.push([name,results])
}
const stages=[]
for(const name of ["FURFROU","MILCERY","PACHIRISU","SKWOVET","SHUCKLE","SLURPUFF"]){
 for(const seed of [17,22,27,1941]){
  const {player,p,room,advance}=environment(seed,name)
  player.items.splice(0,player.items.length)
  if(["SKWOVET","SHUCKLE","SLURPUFF"].includes(name))p.items.add("CHEF_HAT")
  player.synergies=new Synergies(new Map([["GOURMET",5]]))
  for(const e of [...(PassiveEffects[p.passive]??[]),...Array.from(p.items as Iterable<string>).flatMap(i=>ItemEffects[i]??[])])if(e instanceof OnStageStartEffect)e.apply({pokemon:p,player,room})
  const snapshots=[view(player,p,false)]
  for(const ms of [1000,2000,1000]){advance(ms);snapshots.push(view(player,p,false))}
  stages.push([name,seed,snapshots])
 }
}
writeFileSync(join(__dirname,"effects.json"),JSON.stringify({drops,stages}))
