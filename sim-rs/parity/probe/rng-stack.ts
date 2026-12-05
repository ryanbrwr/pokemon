// Debug: print a short stack for every Math.random() call of one case, up to a tick.
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/probe/rng-stack.ts <cases.jsonl> <case-id> [maxTick=0]
import { readFileSync } from "node:fs"
import { runCase } from "../oracle"

const [input, id, maxTickArg] = process.argv.slice(2)
const maxTick = Number(maxTickArg ?? 0)
const fc = readFileSync(input, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)).find((c) => c.id === id)
if (!fc) throw new Error("case not found")
let n = 0
let frames = 0
let current: () => number = Math.random
Object.defineProperty(Math, "random", {
  configurable: true,
  get() {
    return current
  },
  set(fn: () => number) {
    current = () => {
      const v = fn()
      if (n < maxTick) {
        const stack = (new Error().stack ?? "").split("\n").slice(2, 9)
          .map((l) => l.trim().replace(/^at /, "").replace(/\(.*\/app\//, "(").replace(/\(.*\/sim-rs\//, "(")).join(" < ")
        console.log(`#${++n} f${frames} ${stack}`)
      }
      return v
    }
  }
})
runCase(fc, undefined, true, () => {})
void frames
