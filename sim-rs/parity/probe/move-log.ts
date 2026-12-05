// Debug: log every Board.swapCells call (sim time, entities, OnMove effects held) of one case.
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/probe/move-log.ts <cases.jsonl> <case-id>
import { readFileSync } from "node:fs"
import { Board } from "../../../.upstream/app/core/board"
import { runCase } from "../oracle"

const [input, id] = process.argv.slice(2)
const fc = readFileSync(input, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)).find((c) => c.id === id)
if (!fc) throw new Error("case not found")
const proto = Board.prototype as any
const orig = proto.swapCells
proto.swapCells = function (x0: number, y0: number, x1: number, y1: number) {
  const e0 = this.getEntityOnCell(x0, y0)
  const e1 = this.getEntityOnCell(x1, y1)
  const fx = (e: any) => (e ? `${e.name}[${[...e.effectsSet.values()].map((f: any) => f.constructor.name).join(",")}]` : "-")
  console.log(`t=${Date.now()} swap (${x0},${y0})${fx(e0)} -> (${x1},${y1})${fx(e1)}`)
  return orig.call(this, x0, y0, x1, y1)
}
runCase(fc, undefined, true, () => {})
