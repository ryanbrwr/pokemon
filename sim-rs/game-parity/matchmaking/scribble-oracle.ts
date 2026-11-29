// Focused first-partner and avatar checks with the pinned Scribble rule handlers.
import {resolve,join} from "node:path"
import {writeFileSync} from "node:fs"
const req=(m:string)=>require(resolve(".upstream/app",m))
const {spawnDIAYAvatar,pickFirstPartners}=req("core/scribbles")
const {getAvatarString}=req("utils/avatar")
const {PkmIndex,PkmRegionalVariants}=req("types/enum/Pokemon")
const rows=[]
for(const name of ["AEGISLASH_BLADE","HOOPA_UNBOUND","MINIOR_KERNEL_RED","MORPEKO_HANGRY","DARMANITAN_ZEN","COSMOG","COSMOEM","GIMMIGHOUL","NAGANADEL","GHOLDENGO","RATTATA","DIALGA","EGG","RIOLU","SHAYMIN"]){
 for(const shiny of [false,true]){
  const seed=32
  let t=seed,calls=0,uuid=0;
  const saved=Math.random, savedId=crypto.randomUUID;
  Math.random=()=>{calls++;t+=0x6d2b79f5;let v=Math.imul(t ^ t>>>15,t|1);v ^= v+Math.imul(v ^ v>>>7,v|61);return ((v ^ v>>>14)>>>0)/4294967296}
  crypto.randomUUID=(()=> "u"+String(++uuid).padStart(5,"0")) as any
  try{
   const avatar=getAvatarString(PkmIndex[name],shiny,"Normal")
   const p:any={board:new Map(),avatar,money:5,synergies:new Map(),effects:new Set(),randomEggsGiven:[],regionalPokemons:Object.values(PkmRegionalVariants).flat(),flowerPotsSpawnOrder:["YELLOW"]}
   const a=spawnDIAYAvatar(p)
   const partners=pickFirstPartners(p,{preparationId:shiny?"A":"B"})
   rows.push({avatar,shiny,partners,first:p.firstPartner,money:p.money,unit:[a.name,a.ap,a.hp,a.maxHP,a.atk,a.shiny,a.evolution,a.positionX,a.positionY],calls,uuid})
  }finally{Math.random=saved;crypto.randomUUID=savedId}
 }
}
writeFileSync(join(__dirname,"scribbles.json"),JSON.stringify(rows))
