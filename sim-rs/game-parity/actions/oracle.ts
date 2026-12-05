// Execute actual upstream commands with the player's real shop and board.
import {existsSync,readFileSync,writeFileSync} from "node:fs"
import {join,resolve} from "node:path"
import {gunzipSync} from "node:zlib"
const root=["../../..","../../../.."].map(r=>resolve(__dirname,r)).find(p=>existsSync(join(p,".upstream/app")))!
const req=(p:string)=>require(join(root,".upstream/app",p))
const Player=req("models/colyseus-models/player").default
const Shop=req("models/shop").default
const GameRoom=req("rooms/game-room").default
const commands=req("rooms/commands/game-commands")
const trace="1911000000-ccciciii.trace.jsonl.gz"
const initial=JSON.parse(gunzipSync(readFileSync(join(root,"sim-rs/game-parity/data/traces",trace))).toString().split("\n",2)[1])
const samples=[]
async function record(){
 for(let i=0;i<8;i++){
  let seed=1911000000+i,state=seed,calls=0,uid=0
  globalThis.crypto.randomUUID=()=>("u"+String(++uid).padStart(5,"0")) as any
  Math.random=()=>{calls++;state=(state+0x6d2b79f5)|0;let v=Math.imul(state^state>>>15,1|state);v^=v+Math.imul(v^v>>>7,61|v);return((v^v>>>14)>>>0)/4294967296}
  const model:any={players:new Map(),stageLevel:6,phase:0,lightX:3,lightY:2,shop:new Shop(),specialGameRule:null,additionalPokemons:[]}
  const p=new Player("player","player",0,0,"0129/Normal",false,1,new Map(),"","BASIC",model)
  model.players.set("player",p)
  const real=initial.state.players[i===0?"local-player":"seat-"+(i-1)]
  const shop=[...real.shop.slice(0,3),"DITTO","MELTAN","CHARMANDER"]
  p.shop.splice(0,p.shop.length); p.shop.push(...shop)
  p.money=40
  const items=["CHARCOAL","MYSTIC_WATER","HEART_SCALE","HEART_SCALE","BINDING_MOCHI","FLAME_ORB","FIRE_SHARD","AMAZE_MULCH","EXCHANGE_TICKET","FOSSIL_STONE","RECYCLE_TICKET","ITEM_INVALID"].filter(t=>t!=="ITEM_INVALID")
  p.items.push(...items)
  p.berryTreesStages[0]=3
  p.wanderers.set("w",new (req("models/colyseus-models/wanderer").Wanderer)({id:"w",type:"CATCHABLE",pkm:"CHARMANDER",behavior:"SPECTATE",shiny:false}))
  const room={state:model,checkEvolutionsAfterPokemonAcquired:GameRoom.prototype.checkEvolutionsAfterPokemonAcquired,
      checkEvolutionsAfterItemAcquired:GameRoom.prototype.checkEvolutionsAfterItemAcquired,getTeamSize:GameRoom.prototype.getTeamSize,givePendingPokemons:GameRoom.prototype.givePendingPokemons,broadcast(){}}
  const client={auth:{uid:"player"},send(){}}
  function view(){
    const board=Array.from(p.board.values(),(v:any)=>[v.id,v.name,v.positionX,v.positionY,v.action,v.stacks,v.stars,v.hp,v.atk,v.ap,v.speed,v.tm,v.skill,Array.from(v.items).join(","),Array.from(v.types).join(","),Array.from(v.dishes).join(","),v.shiny].join(":"))
    return [calls,uid,p.money,p.shopFreeRolls,p.shopLocked,p.boardSize,p.experienceManager.level,p.experienceManager.experience,p.gameStats.rerollCount,
      p.gameStats.rerollCountSinceLastDitto,p.gameStats.dittosUsed,Array.from(p.items).join(","),Array.from(p.shop).join(","),board.join(";"),
      Array.from(p.berryTreesStages).join(","),Array.from(p.berryTreesType).join(","),Array.from(p.synergies).map(([k,v]:any)=>k+":"+v).join(","),
      Array.from(p.effects).join(","),Array.from(p.wanderers.keys()).join(","),Array.from(p.titles).join(","),Array.from(p.pokemonsPlayed).join(",")].map(String)
  }
  const steps:any[]=[]
  async function step(kind:string, payload:any={}) {
    const cmd="On"+kind+"Command"
    const op=new commands[cmd]()
    op.state=model;op.room=room
    const arg=["BuyPokemon","RemoveFromShop","PokemonCatch","PickBerry"].includes(kind)?{...payload,playerId:"player",client}:
      ["DragDropPokemon","DragDropCombine","DragDropItem"].includes(kind)?{client,detail:payload}:
      ["ShopReroll","Lock","LevelUp"].includes(kind)?"player":{client,...payload}
    await op.execute(arg)
    steps.push({cmd,payload,view:view()})
  }
  const start=view()
  await step("Lock")
  await step("PickBerry",{berryIndex:0})
  await step("PickBerry",{berryIndex:0})
  await step("RemoveFromShop",{index:1})
  await step("BuyPokemon",{index:0})
  const first=Array.from(p.board.keys())[0]
  await step("SwitchBenchAndBoard",{pokemonId:first})
  const pos=p.board.get(first)
  const spot=pos.positionY*8+pos.positionX
  await step("DragDropItem",{zone:"board",index:spot,id:"CHARCOAL"})
  await step("DragDropItem",{zone:"board",index:spot,id:"MYSTIC_WATER"})
  await step("DragDropItem",{zone:"board",index:spot,id:"BINDING_MOCHI"})
  await step("DragDropItem",{zone:"board",index:spot,id:"FLAME_ORB"})
  await step("DragDropItem",{zone:"board",index:spot,id:"FIRE_SHARD"})
  await step("DragDropPokemon",{id:first,x:7,y:3})
  await step("UseItem",{item:"POTION"})
  await step("DragDropCombine",{itemA:"EXCHANGE_TICKET",itemB:"FOSSIL_STONE"})
  await step("DragDropCombine",{itemA:"HEART_SCALE",itemB:"HEART_SCALE"})
  const last=p.items.at(-1)
  await step("DragDropCombine",{itemA:"RECYCLE_TICKET",itemB:last})
  await step("BuyPokemon",{index:3})
  const ditto=Array.from(p.board.values()).find((p:any)=>p.name==="DITTO") as any
  await step("DragDropPokemon",{id:ditto.id,x:7,y:3})
  await step("PokemonCatch",{id:"w"})
  await step("BuyPokemon",{index:5})
  await step("LevelUp")
  await step("ShopReroll")
  await step("SwitchBenchAndBoard",{pokemonId:first})
  await step("SellPokemon",{pokemonId:first})
  await step("SellPokemon",{pokemonId:first})
  await step("DragDropItem",{zone:"berry-tree-zone",index:0,id:"AMAZE_MULCH"})
  await step("DragDropPokemon",{id:"nobody",x:3,y:2})
  samples.push({seed,shop,items,start,steps})
 }
 writeFileSync(join(__dirname,"expected.json"),JSON.stringify({trace,samples}))
}
record().catch(e=>{console.error(e);process.exitCode=1})
