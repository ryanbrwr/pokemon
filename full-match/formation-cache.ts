import { createHash } from "node:crypto"
import { mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { basename, join } from "node:path"
import type { Scenario, Side } from "../types"

const directory = process.env.PAC_FORMATION_CACHE_DIR
const entries = new Map<string, number>()
const limit = 4096
let createdDirectory = false
let cacheUnavailable = false

// Native snapshots use random UUIDs. Combat uses the ordered units and their relationships,
// so canonicalize those IDs by roster position when matching otherwise identical inputs.
function formationSide(side: Side) {
  return { ...side, units: side.units.map(({ id: _id, ...unit }) => unit) }
}

export function cachedFormation(
  scenario: Scenario, threats: Side[], depth: number, evaluate: () => number
) {
  // Shadow comparisons must exercise both engines, including formations seen in earlier runs.
  if (!directory || cacheUnavailable || depth !== 0 || process.env.PAC_RUST_COMBAT_COMPARE === "1") return evaluate()
  const inputs = JSON.stringify([
    process.env.PAC_RUST_COMBAT === "1" ? ["rust", basename(process.env.PAC_SIM_NODE ?? "")] : "ts",
    scenario.stage, scenario.rule, formationSide(scenario.player), threats.map(formationSide)
  ])
  const key = createHash("sha256").update(inputs).digest("hex")
  const previous = entries.get(key)
  if (previous !== undefined) return previous

  if (!createdDirectory) {
    try {
      mkdirSync(directory, { recursive: true })
      createdDirectory = true
    } catch {
      cacheUnavailable = true
      return evaluate()
    }
  }
  const path = join(directory, key)
  let winner: number | undefined
  try {
    const saved = readFileSync(path, "utf8")
    if (/^[0-3]$/.test(saved)) winner = Number(saved)
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") {
      cacheUnavailable = true
      return evaluate()
    }
  }
  if (winner === undefined) {
    winner = evaluate()
    // Separate worker processes may compute the same formation concurrently.
    try { writeFileSync(path, String(winner), { flag: "wx" }) }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") cacheUnavailable = true
    }
  }

  if (entries.size === limit) entries.delete(entries.keys().next().value!)
  entries.set(key, winner)
  return winner
}
