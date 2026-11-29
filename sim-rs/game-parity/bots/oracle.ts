// Verify Bot's asynchronous lookup boundary and board rotations using the pinned methods.
import { existsSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { webcrypto } from "node:crypto"
const lab = [resolve(__dirname,"../../.."),resolve(__dirname,"../../../..")].find(p=>existsSync(join(p,".upstream/app")))!
const upstream = (p:string) => require(join(lab, ".upstream/app", p))
const Bot = upstream("core/bot").default
const BotManager = upstream("core/bot-manager").default
const {BotV2} = upstream("models/mongo-models/bot-v2")
const Player = upstream("models/colyseus-models/player").default
const GameState = upstream("rooms/states/game-state").default
let seed=5172, draws=0, ids=0
Math.random=()=>{draws++;let t=seed+=0x6d2b79f5;t=Math.imul(t^(t>>>15),t|1);t^=t+Math.imul(t^(t>>>7),t|61);return ((t^(t>>>14))>>>0)/4294967296}
;(webcrypto as any).randomUUID=()=> "u"+(++ids).toString().padStart(5,"0")
;(globalThis.crypto as any).randomUUID=(webcrypto as any).randomUUID

async function generate(){
  const state=new GameState("","",true,"CLASSIC",null,null,null)
  const p=new Player("bot","bot",0,1,"0001/Normal",true,1,new Map(),"","BOT",state)
  state.players.set(p.id,p)
  const boards=[
    [{name:"ABRA",x:0,y:1,items:["TM_RAGE","TM_COUNTER","MAGNET","MAGNET"],shiny:true,emotion:"Happy"},
     {name:"BULBASAUR",x:1,y:2,items:["TM_COUNTER","CHARCOAL"]},{name:"VESPIQUEN",x:2,y:2}],
    [{name:"MELOETTA",x:3,y:3,shiny:true,emotion:"Shouting"},{name:"ZORUA",x:4,y:3}],
    [{name:"CHERRIM",x:3,y:2,items:["SHINY_STONE"]},{name:"VESPIQUEN",x:4,y:3}],
    [{name:"RATTATA",x:0,y:0},{name:"MACHOP",x:1,y:3,items:["TM_RETURN"]}]
  ]
  const steps=Array.from({length:31},(_,i)=>({roundsRequired:[0,2,3,1][i%4],board:boards[i%4]}))
  const manager=new BotManager()
  const oldFindOne=BotV2.findOne
  let finish:any
  BotV2.findOne=()=>new Promise(resolve=>{finish=resolve})
  seed=2159;draws=0;ids=1000
  try {
    manager.addBot(p)
    const bot=manager.bots[0]
    manager.updateBots()
    finish({steps})
    await Promise.resolve()
    const frames:any[]=[]
    const frame=()=>({
      step:bot.step,progress:bot.progress,draws,ids,
      board:[...p.board.values()].map(u=>[u.id,u.name,u.index,u.positionX,u.positionY,u.emotion,u.shiny,u.skill,u.tm,u.maxPP,u.range,[...u.items]]),
      pots:p.flowerPots.map(u=>[u.name,u.action,u.shiny,u.emotion]),
      wands:[...p.fairyWands],items:[...p.items],played:[...p.pokemonsPlayed]
    })
    frames.push(frame())
    for(let i=0;i<53;i++){manager.updateBots();frames.push(frame())}
    writeFileSync(join(__dirname,"expected.json"),JSON.stringify({steps,frames}))
  } finally { BotV2.findOne=oldFindOne }
}
generate().catch(e=>{console.error(e);process.exitCode=1})
