// Generate differential fixtures from the pinned board helpers, using deterministic layouts.
import { existsSync, writeFileSync } from "node:fs"
import { resolve } from "node:path"
const upstream = [resolve(__dirname, "../../../..", ".upstream/app"), resolve(__dirname, "../../..", ".upstream/app")].find(existsSync)!
const boardUtils = require(resolve(upstream, "utils/board"))
const { SpecialGameRule } = require(resolve(upstream, "types/enum/SpecialGameRule"))
const cases = []
for (let i=0;i<64;i++) {
  const mons: {positionX:number,positionY:number}[]=[]
  for (let y=0;y<4;y++) for (let x=0;x<8;x++) {
    if ((7*x+11*y+i) % 13 < i%14) mons.push({positionX:x,positionY:y})
  }
  const board = new Map(mons.map((m,index)=>[String(index),m]))
  const field = [0,1,2,2.5,3,4].map(range => boardUtils.getFirstAvailablePositionOnBoard(board,range) ?? null)
  cases.push({mons, free:boardUtils.getFreeSpaceOnBench(board), bench:boardUtils.getFirstAvailablePositionInBench(board), field,
    maxTeam:boardUtils.getMaxTeamSize(i, i%2?SpecialGameRule.CROWDED:null)})
}
writeFileSync(resolve(__dirname,"board-cases.json"),JSON.stringify(cases))
