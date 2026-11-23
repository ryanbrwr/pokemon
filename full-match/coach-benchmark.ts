import { readFile, writeFile } from "node:fs/promises"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { askCodex } from "./coach.mjs"

type Option = { kind: string; move: string; evidence?: Record<string, unknown> }
type Case = {
  id: string
  source: string
  seconds: number
  player: string
  patch: string
  kind: "economy" | "legendary" | "item"
  partialOptions?: boolean
  state: Record<string, unknown>
  options: Option[]
  actual: number
  observed: string
}

function optionEvidence(test: Case, option: Option) {
  const pokemon = option.evidence?.pokemon
  if (test.patch !== "6.11" || option.kind !== "draft" || typeof pokemon !== "string" || !(pokemon in Pkm)) return option
  const data = getPokemonData(pokemon as Pkm)
  return { ...option, evidence: { ...option.evidence, units: [{
    name: data.name, hp: data.hp, pp: data.pp, range: data.range, stars: data.stars,
    skill: data.skill, passive: data.passive, traits: data.types
  }] } }
}

async function main() {
  const files = process.argv.slice(2).filter(arg => !arg.startsWith("--"))
  const output = process.argv.find(arg => arg.startsWith("--output="))?.slice(9)
  const repeats = Number(process.argv.find(arg => arg.startsWith("--repeats="))?.slice(10) ?? 1)
  if (files.length === 0 || !Number.isInteger(repeats) || repeats < 1 || repeats > 5) {
    throw new Error("Pass review fixture JSON files and optionally --output=PATH and --repeats=1..5")
  }
  const cases: Case[] = (await Promise.all(files.map(async file => JSON.parse(await readFile(file, "utf8"))))).flat()
  const ids = new Set(cases.map(test => test.id))
  if (ids.size !== cases.length || !cases.every(test => test.options.length >= 2 && test.options[test.actual])) {
    throw new Error("Every decision needs a unique ID and a valid human action")
  }

  // Replay clips do not preserve the full schema state. Benchmark the live
  // selector with transcribed context and candidates. Keep the labels, source,
  // and post-decision narration out of model input.
  const jobs = cases.flatMap(test => Array.from({ length: repeats }, (_, run) => ({ test, run })))
  const results = new Map(cases.map(test => [test.id, new Array<number | null>(repeats).fill(null)]))
  let index = 0
  await Promise.all(Array.from({ length: Math.min(4, jobs.length) }, async () => {
    while (index < jobs.length) {
      const { test, run } = jobs[index++]
      // Reverse option order on alternating trials to expose position bias.
      const order = test.options.map((_, i) => i)
      if (run % 2) order.reverse()
      try {
        const { choice } = await askCodex("coach", { ...test.state,
          candidates: order.map((option, choice) => ({ ...optionEvidence(test, test.options[option]), choice })) })
        if (Number.isInteger(choice) && order[choice] !== undefined) results.get(test.id)![run] = order[choice]
      } catch (error) {
        console.error(test.id, (error as Error).message)
      }
    }
  }))

  const rows = cases.map(test => {
    const answers = results.get(test.id)!
    return {
      id: test.id, player: test.player, patch: test.patch, category: test.kind,
      url: `https://www.youtube.com/watch?v=${test.source}&t=${test.seconds}s`,
      partialOptions: Boolean(test.partialOptions), human: test.options[test.actual].move,
      coach: answers.map(answer => answer === null ? null : test.options[answer].move),
      agrees: answers.filter(answer => answer === test.actual).length,
      valid: answers.filter(answer => answer !== null).length, trials: answers.length, observed: test.observed
    }
  })
  const totals = rows.reduce<Record<string, { cases: number; agreements: number; valid: number; trials: number }>>((out, row) => {
    const key = row.partialOptions ? row.category + "-limited-alternatives" : row.category
    const count = out[key] ??= { cases: 0, agreements: 0, valid: 0, trials: 0 }
    count.cases++
    count.agreements += row.agrees
    count.valid += row.valid
    count.trials += row.trials
    return out
  }, {})
  const report = { methodology: "Agreement of the production Codex selector with observed expert moves on transcribed video state and curated legal alternatives. No raw replay state, combat simulations, or labels were sent to the model. Agreement is descriptive, and selected clips and repeat queries are not independent.", repeats, totals, rows }
  const serialized = JSON.stringify(report, null, 2) + "\n"
  if (output) await writeFile(output, serialized)
  console.log(serialized)
}
void main().catch(error => { console.error(error); process.exitCode = 1 })
