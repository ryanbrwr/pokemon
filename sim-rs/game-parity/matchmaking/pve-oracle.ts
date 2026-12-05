// Write seeded PvE expectations using the pinned stage functions and PokemonFactory.
import { resolve, join } from "node:path"
import { writeFileSync } from "node:fs"
const {PVEStages} = require(resolve(".upstream/app/models/pve-stages"))
const Factory = require(resolve(".upstream/app/models/pokemon-factory")).default
const fixtures = []
for (const [key, stage] of Object.entries<any>(PVEStages)) {
  for (const shiny of [false, true]) {
    for (let sample = 0; sample < 3; ++sample) {
      const seed = Number(key) * 50 + sample
      let calls = 0, uuid = 0, t = seed
      const rng = Math.random, id = crypto.randomUUID
      Math.random = () => {
        ++calls
        t += 0x6D2B79F5
        let x = Math.imul(t ^ t >>> 15, t | 1)
        x ^= x + Math.imul(x ^ x >>> 7, x | 61)
        return ((x ^ x >>> 14) >>> 0) / 4294967296
      }
      crypto.randomUUID = (() => "u" + String(++uuid).padStart(5, "0")) as typeof crypto.randomUUID
      try {
        const p = {board: sample ? [{name: "CHARCADET"}, {name: "ZACIAN"}] : [],
          pokemonsTrainingInDojo: [], synergies: new Map([["PSYCHIC",sample === 2 ? 3 : 0]]),
          randomComponentsGiven: ["MYSTIC_WATER"],
          atlasManager: {unlockedNodes: new Set(sample === 2 ? ["root", "marowak"] : ["root"])}}
        const rewards = stage.getRewards?.(p, shiny) ?? []
        const offers = stage.getRewardsPropositions?.(p, shiny) ?? []
        const board = [...Factory.makePveBoard(stage, shiny, sample > 0).values()].map(p =>
          [p.name,p.id,p.positionX,p.positionY,p.hp,p.maxHP,p.atk,p.def,p.speDef,p.ap,p.speed,p.pp,p.shiny,p.emotion,[...p.items]])
        fixtures.push({seed,stage:Number(key),shiny,sample,calls,uuid,rewards,offers,given:p.randomComponentsGiven,board})
      } finally { Math.random = rng; crypto.randomUUID = id }
    }
  }
}
writeFileSync(join(__dirname,"pve-fixtures.jsonl"),fixtures.map(v=>JSON.stringify(v)).join("\n")+"\n")
