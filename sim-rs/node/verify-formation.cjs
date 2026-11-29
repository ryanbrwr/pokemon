// Compare the native planner to the fleet's original eight-fight formation loop.
// Run with node sim-rs/node/verify-formation.cjs [path/to/pac_sim.node].
const assert = require("node:assert/strict")
const { readFileSync } = require("node:fs")
const { join, resolve } = require("node:path")
const addon = require(process.argv[2] ? resolve(process.argv[2]) : join(__dirname, "pac_sim.node"))
const cases = readFileSync(join(__dirname, "../parity/data/cases.jsonl"), "utf8")
  .trimEnd().split("\n").map(JSON.parse)

function reference(player, threats, stage, rule) {
  let winner = 0
  let bestScore = -Infinity
  for (const [index, offset] of [0, 0, -1, 1].entries()) {
    const candidate = { ...player, units: player.units.map(unit => unit.y > 0
      ? { ...unit, x: ((index === 1 ? 7 - unit.x : unit.x) + offset + 8) % 8 }
      : unit) }
    let total = 0
    for (const [scout, threat] of threats.entries()) {
      const red = scout === 1
      const fight = { id: "formation", blue: red ? threat : candidate, red: red ? candidate : threat,
        stage, seed: stage * 83 + scout, rule, tickMs: 25 }
      const result = JSON.parse(addon.runFight(JSON.stringify(fight)))
      assert.ok(!result.error && !result.unsupported.length)
      total += red && result.outcome !== "draw" ? -result.hpSwing : result.hpSwing
    }
    if (total / 2 >= bestScore + 2) {
      winner = index
      bestScore = total / 2
    }
  }
  return winner
}

let tested = 0
for (let i = 0; i < cases.length; i += 13) {
  const { blue: player, red, stage, rule = null } = cases[i]
  const threats = [red, cases[(i + 137) % cases.length].red]
  const actual = addon.chooseFormation(JSON.stringify({ player, threats, stage, rule }))
  assert.equal(actual, reference(player, threats, stage, rule), cases[i].id)
  tested++
}
console.log(`${tested} formation decisions matched`)
