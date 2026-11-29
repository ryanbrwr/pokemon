// Generate compact matchup fixtures from real final lobby histories.
// Run from the lab root with tsx --tsconfig tsconfig.full.json <this file>.
import { readdirSync, readFileSync, writeFileSync } from "node:fs"
import { gunzipSync } from "node:zlib"
import { resolve, join } from "node:path"
const { selectMatchups, selectDoubleUpMatchups } = require(resolve(".upstream/app/core/matchmaking"))
const logs = resolve("sim-rs/game-parity/data/logs")
const fixtures = []
for (const file of readdirSync(logs).filter(f => f.endsWith(".gz")).sort().slice(0, 4)) {
  const lines = gunzipSync(readFileSync(join(logs, file))).toString().trim().split("\n")
  const end = JSON.parse(lines.at(-1)!)
  const seed = JSON.parse(lines[0]).seed
  for (let alive = 0; alive <= 8; ++alive) {
    for (const doubleUp of [false, true]) {
      const players = Object.values<any>(end.state.players).map((p, i) => ({
        id: p.id, alive: i < alive, doubleUpTeamId: String(i % 4),
        opponents: Object.entries(p.opponents), history: p.history.map((h: any) => h.id)
      }))
      const state = { players: players.map(p => ({
        ...p, opponents: new Map(p.opponents), history: p.history.map(id => ({id}))
      })) }
      let counter = 0, t = seed
      const saved = Math.random
      Math.random = () => {
        ++counter
        t += 0x6D2B79F5
        let x = Math.imul(t ^ t >>> 15, t | 1)
        x ^= x + Math.imul(x ^ x >>> 7, x | 61)
        return ((x ^ x >>> 14) >>> 0) / 4294967296
      }
      try {
        const result = (doubleUp ? selectDoubleUpMatchups : selectMatchups)(state) ?? []
        fixtures.push({seed, players, doubleUp, calls: counter, pairs: result.map((m: any) =>
          [m.bluePlayer.id, m.redPlayer.id, m.count, m.distance, Boolean(m.ghost)])})
      } finally { Math.random = saved }
    }
  }
}
writeFileSync(join(__dirname, "fixtures.jsonl"), fixtures.map(f => JSON.stringify(f)).join("\n") + "\n")
