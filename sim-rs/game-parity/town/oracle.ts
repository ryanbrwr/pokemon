// Focused differential cases for encounter rewards, portal symbols, timers and shared draws.
import {existsSync,writeFileSync} from "node:fs"
import {resolve,join} from "node:path"
const lab=["../../..","../../../.."].map(p=>resolve(__dirname,p)).find(p=>existsSync(join(p,".upstream/app")))!
const req=(p:string)=>require(join(lab,".upstream/app",p))
const {MiniGame}=req("core/mini-game"), {TownEncounters}=req("types/enum/TownEncounter")
const {SynergyArray}=req("types/enum/Synergy"), {default:Synergies}=req("models/colyseus-models/synergies")
const out=[]
for(const [j,encounter] of [null,...Object.values(TownEncounters)].entries())for(const stage of [4,12,20,30]){
    const seed=1000+j*32+stage
    let n=seed,calls=0,uuid=0
    Math.random=()=>{calls++;n=(n+0x6d2b79f5)|0;let z=Math.imul(n^n>>>15,1|n);z^=z+Math.imul(z^z>>>7,61|z);return ((z^z>>>14)>>>0)/4294967296}
    globalThis.crypto.randomUUID=()=>("u"+String(++uuid).padStart(5,"0")) as any
    const players=new Map()
    for(let i=0;i<5;i++){
        const syns=new Synergies()
        SynergyArray.forEach((s:string,k:number)=>syns.set(s,(k*3+i*j+stage)%7))
        players.set("p"+i,{id:"p"+i,synergies:syns})
    }
    const state={stageLevel:stage,townEncounter:encounter,players},timers:any[]=[]
    const room={state,clock:{setTimeout:(fn:any,time:number)=>timers.push([fn,time])}}
    const mg=new MiniGame(room)
    mg.create(new Map(),new Map(),new Map(),new Map())
    mg.alivePlayers=[...players.values()]
    mg.alivePlayers.forEach((p:any,i:number)=>mg.avatars.set(p.id,{id:p.id,x:i*10,y:i*7}))
    const items=mg.pickRandomItems(state)
    mg.initializePortalCarousel(stage,room)
    timers.forEach(([fn])=>fn())
    const symbols=[...mg.symbols.values()].map((s:any)=>[s.id,s.synergy,s.x,s.y,s.index,s.portalId])
    out.push({j,encounter,seed,stage,items,calls,uuid,timers:timers.map(t=>t[1]),symbols,
        portals:[...mg.portals.values()].map((p:any)=>[p.id,p.map]),
        groups:[...mg.symbolsByPortal].map(([k,v]:any)=>[k,v.map((s:any)=>s.id)])})
}
writeFileSync(join(__dirname,"expected.json"),JSON.stringify(out))
