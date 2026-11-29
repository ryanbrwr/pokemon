// Differential phase-command fixtures from the pinned upstream, independent of town steering.
import { existsSync,writeFileSync } from "node:fs"
import {join,resolve} from "node:path"
import {webcrypto} from "node:crypto"
const lab=[resolve(__dirname,"../../.."),resolve(__dirname,"../../../..")].find(p=>existsSync(join(p,".upstream/app")))!
const req=(p:string)=>require(join(lab,".upstream/app",p))
const {default:Player}=req("models/colyseus-models/player")
const {default:factory}=req("models/pokemon-factory")
const {default:GameState}=req("rooms/states/game-state")
const GameRoom=req("rooms/game-room").default
const {OnUpdatePhaseCommand}=req("rooms/commands/game-commands")
const {Pkm}=req("types/enum/Pokemon"),{Item}=req("types/enum/Item")
let seed=0,draws=0,uuid=0
Math.random=()=>{draws++;let t=seed+=0x6d2b79f5;t=Math.imul(t^(t>>>15),t|1);t^=t+Math.imul(t^(t>>>7),t|61);return ((t^(t>>>14))>>>0)/4294967296}
;(webcrypto as any).randomUUID=()=>"u"+(++uuid).toString().padStart(5,"0")
;(globalThis.crypto as any).randomUUID=(webcrypto as any).randomUUID
const cases=[]
for(const stage of [1,2,4,5,8,9,14,19,25,36]){
  for(const rule of [null,"TECHNOLOGIC","GO_BIG_OR_GO_HOME","OMELETTE_COOK","BLOOD_MONEY"]){
    seed=54321;draws=uuid=0
    const state=new GameState("","",true,"CLASSIC",null,null,null)
    state.stageLevel=stage;state.specialGameRule=rule;state.lightX=3;state.lightY=2
    const room:any={state,clients:[],getTeamSize:GameRoom.prototype.getTeamSize,additionalUncommonPool:[Pkm.MEOWTH,Pkm.SANDSHREW],additionalRarePool:[],additionalEpicPool:[]}
    const cmd=new OnUpdatePhaseCommand();Object.assign(cmd,{state,room,clock:{setTimeout(){}}})
    const p=new Player("p","p",0,0,"0001/Normal",false,1,new Map(),"","BASIC",state)
    state.players.set(p.id,p)
    p.money=43;p.streak=3;p.life=100
    p.items.push(Item.GIMMIGHOUL_COIN,Item.AMULET_COIN,Item.RED_SCALE,Item.TART_APPLE,Item.SWEET_APPLE)
    const names=[Pkm.BULBASAUR,Pkm.RATTATA,Pkm.MAGIKARP]
    names.forEach((name,i)=>{
      const mon=factory.createPokemonFromName(name,p);mon.positionX=i;mon.positionY=0
      if(i===0) mon.items.add(Item.AMULET_COIN)
      p.board.set(mon.id,mon)
    })
    const before=[draws,uuid]
    cmd.initializePickingPhase();cmd.checkForLazyTeam();cmd.computeIncome(stage===1,rule);cmd.spawnBabyEggs(p,stage===1)
    cases.push({stage,rule,time:state.time,phase:state.phase,shiny:state.shinyEncounter,
      level:p.experienceManager.level,experience:p.experienceManager.experience,expNeeded:p.experienceManager.expNeeded,
      items:[...p.items],money:p.money,interest:p.interest,maxInterest:p.maxInterest,
      choices:[...p.choices].map(c=>[c.type,[...c.items],[...c.pokemons]]),
      board:[...p.board.values()].map(u=>[u.name,u.positionX,u.positionY,u.hp,u.atk]),boardSize:p.boardSize,draws:draws-before[0],ids:uuid-before[1]})
  }
}
writeFileSync(join(__dirname,"expected.json"),JSON.stringify(cases))

const rounds=[]
const originalTimeout=globalThis.setTimeout
for(const stage of [1,2,3,4,9,14,19,24,28,32,36,40]) {
  seed=65432;uuid=draws=0
  const state=new GameState("","",true,"CLASSIC",null,null,null)
  state.stageLevel=stage;state.lightX=3;state.lightY=2;state.shinyEncounter=true
  const timers:{run:Function,delay:number}[]=[]
  const clock={setTimeout:(run:Function,delay:number)=>{timers.push({run,delay})}}
  globalThis.setTimeout=clock.setTimeout as any
  const room={state,clients:[],clock,_listing:{unlisted:true},broadcast(){},setMetadata(){},rankPlayers:GameRoom.prototype.rankPlayers,computeRoundDamage:GameRoom.prototype.computeRoundDamage}
  const cmd=new OnUpdatePhaseCommand();Object.assign(cmd,{state,room,clock})
  for(let i=0;i<3;i++){
    const p=new Player("p"+i,"p"+i,0,0,"0001/Normal",false,i+1,new Map(),"","BASIC",state)
    state.players.set(p.id,p)
    const u=factory.createPokemonFromName([Pkm.BULBASAUR,Pkm.RATTATA,Pkm.MAGIKARP][i],p)
    u.positionX=i;u.positionY=i+1;p.board.set(u.id,u);p.updateSynergies()
  }
  const before=[draws,uuid]
  cmd.initializeFightingPhase()
  // The Colyseus room clock invokes equally-due countdowns in reverse registration order.
  timers.filter(t=>t.delay===2500).reverse().forEach(t=>t.run())
  const snapshot=()=>({stage:state.stageLevel,time:state.time,phase:state.phase,roundTime:state.roundTime,paused:state.simulationPaused,draws:draws-before[0],ids:uuid-before[1],players:[...state.players.values()].map(p=>({id:p.id,opponent:p.opponentId,name:p.opponentName,avatar:p.opponentAvatar,title:p.opponentTitle,team:p.team,rank:p.rank,life:p.life,money:p.money,shop:[...p.shop],items:[...p.items],level:p.experienceManager.level,rewards:[...p.pveRewards],proposals:[...p.pveRewardsPropositions],history:[...p.history].map(h=>[h.id,h.result,h.weather]),opponents:[...p.opponents]})),fights:[...state.simulations.values()].map(f=>[f.bluePlayerId,f.redPlayerId,f.weather,f.isGhostBattle,f.started,f.finished,f.blueTeam.size,f.redTeam.size])})
  const started=snapshot()
  cmd.stopFightingPhase()
  rounds.push({stage,started,stopped:snapshot()})
}
globalThis.setTimeout=originalTimeout
writeFileSync(join(__dirname,"rounds.json"),JSON.stringify(rounds))
