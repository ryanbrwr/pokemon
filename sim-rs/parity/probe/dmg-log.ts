// Debug: log every PokemonState.handleDamage call of one case (sim time, target, damage, attacker, short stack).
// Usage: tsx --tsconfig tsconfig.full.json sim-rs/parity/probe/dmg-log.ts <cases.jsonl> <case-id> [targetName] [--stack]
import { readFileSync } from "node:fs"
import PokemonState from "../../../.upstream/app/core/pokemon-state"
import { runCase } from "../oracle"

const args = process.argv.slice(2)
const withStack = args.includes("--stack")
const [input, id, targetName] = args.filter((a) => !a.startsWith("--"))
const fc = readFileSync(input, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)).find((c) => c.id === id)
if (!fc) throw new Error("case not found")
const proto = PokemonState.prototype as any
const orig = proto.handleDamage
proto.handleDamage = function (params: any) {
  const p = params.target
  if (!targetName || targetName === "" || p?.name === targetName) {
    const stack = withStack
      ? " " + (new Error().stack ?? "").split("\n").slice(2, 8).map((l) => l.trim().replace(/^at /, "").replace(/\(.*\/app\//, "(")).join(" < ")
      : ""
    console.log(`t=${Date.now()} ${p?.name} dmg=${params.damage} type=${params.attackType} from=${params.attacker?.name}${stack}`)
  }
  return orig.call(this, params)
}
const origAttack = proto.attack
proto.attack = function (pokemon: any, board: any, target: any, isTripleAttack?: boolean) {
  if (args.includes("--attacks")) console.log(`a=${Date.now()} ${pokemon?.name} -> ${target?.name} triple=${!!isTripleAttack}`)
  return origAttack.call(this, pokemon, board, target, isTripleAttack)
}
runCase(fc, undefined, true, () => {})
