// Nine captured lineup decisions checked against the JS planner's per-fight reference.
// Run with node sim-rs/node/verify-lineup.cjs [path/to/pac_sim.node].
const assert = require("node:assert/strict")
const { readFileSync } = require("node:fs")
const { join, resolve } = require("node:path")
const { gunzipSync } = require("node:zlib")

const addon = require(process.argv[2] ? resolve(process.argv[2]) : join(__dirname, "pac_sim.node"))
const path = join(__dirname, "fixtures", "lineup-trials.json.gz")
const fixtures = JSON.parse(gunzipSync(readFileSync(path)).toString("utf8"))
for (const { request, expected } of fixtures) {
  const result = addon.chooseLineup(JSON.stringify(request))
  assert.deepEqual(result === null ? null : JSON.parse(result), expected)
}
console.log(`${fixtures.length} captured lineup decisions matched`)
