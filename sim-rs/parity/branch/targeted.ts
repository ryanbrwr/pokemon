// Hand-built fights aimed at specific upstream branches that random corpora never reach.
// Each entry names the branch it is built for; gen-branch.ts keeps it only if it really executes
// a branch arm nothing else executed (so a label that never shows up in branch-selection.json
// means the scenario missed and the branch is listed as remaining in REPORT.md).
import type { FightCase } from "../oracle"
import type { Unit, Side } from "../../../types"

export type Targeted = { label: string; fc: FightCase }

type U = Partial<Unit> & { name: string; x: number; y: number }
let n = 0
const unit = (u: U): Unit => ({ id: "t" + n++, items: [], ...u })
const side = (units: U[], extra: Partial<Side> & { playerState?: any } = {}): Side => ({ name: "s", units: units.map(unit), items: [], level: 9, ...extra })
const fight = (label: string, blue: Side, red: Side, extra: Partial<FightCase> = {}): Targeted =>
  ({ label, fc: { id: label, stage: 20, seed: 7 + label.length * 131, blue, red, tickMs: 25, ...extra } })
// a sturdy, slow opposing line so the scenario has time to play out
const wall = (y = 3): U[] => [
  { name: "SHUCKLE", x: 2, y, stars: 3 }, { name: "SHUCKLE", x: 3, y, stars: 3 }, { name: "SHUCKLE", x: 4, y, stars: 3 }, { name: "SHUCKLE", x: 5, y, stars: 3 }
]
const fast = { maxPP: 10 }

export function targetedCases(): Targeted[] {
  const out: Targeted[] = []
  const stars = [1, 2, 3, 4]

  // HYPER_DRILL: ground holes are always read from the BLUE player at the target's index, so the
  // caster is red and hits blue units whose hole depth is already 5 (double damage) or < 5 (dig).
  for (const s of stars) {
    out.push(fight(`hyper-drill-holes5-s${s}`, side(wall(3), { playerState: { groundHoles: Array(32).fill(5) } }),
      side([{ name: "DUDUNSPARCE", x: 3, y: 3, stars: s, stats: fast }, { name: "DUDUNSPARCE", x: 4, y: 3, stars: s, stats: fast }])))
    out.push(fight(`hyper-drill-holes4-s${s}`, side(wall(3), { playerState: { groundHoles: Array(32).fill(4) } }),
      side([{ name: "DUDUNSPARCE", x: 3, y: 3, stars: s, stats: fast, items: ["REAPER_CLOTH"] }])))
  }

  // TERRAIN_PULSE: allies with each field next to allies without one (propagation + each field bonus)
  const herbs = ["HERBA_MYSTICA_SOUR", "HERBA_MYSTICA_SPICY", "HERBA_MYSTICA_SWEET", "HERBA_MYSTICA_BITTER"]
  for (const s of stars) {
    for (let k = 0; k < 4; k++) {
      const blue: U[] = [
        { name: "ARBOLIVA", x: 3, y: 2, stars: s, stats: fast, ...(k === 3 ? { dishes: [herbs[0]] } : {}) },
        { name: "SHUCKLE", x: 2, y: 2, dishes: [herbs[k]] },
        { name: "SHUCKLE", x: 4, y: 2, dishes: [herbs[(k + 1) % 4]] },
        { name: "SHUCKLE", x: 3, y: 3, dishes: [herbs[(k + 2) % 4]] },
        { name: "MAGIKARP", x: 2, y: 3 }, { name: "MAGIKARP", x: 4, y: 3 }, { name: "MAGIKARP", x: 3, y: 1 }, { name: "MAGIKARP", x: 1, y: 2 }, { name: "MAGIKARP", x: 5, y: 2 }
      ]
      out.push(fight(`terrain-pulse-k${k}-s${s}`, side(blue), side(wall(3))))
    }
  }

  // COLUMN_CRUSH: first cast builds a pillar, second throws it (pillar already on board)
  for (const s of stars) {
    out.push(fight(`column-crush-s${s}`, side([{ name: "CONKELDURR", x: 3, y: 1, stars: s, stats: { maxPP: 5 } }, { name: "SHUCKLE", x: 3, y: 3 }]), side(wall(3))))
    // only one enemy, far away: throw without a target in sight
    out.push(fight(`column-crush-lone-s${s}`, side([{ name: "CONKELDURR", x: 0, y: 1, stars: s, stats: { maxPP: 5 } }]), side([{ name: "SHUCKLE", x: 7, y: 1, stars: 3 }])))
  }

  // HEART_SWAP while carrying negative statuses (possessed / charmed / cursed / locked / fatigued)
  out.push(fight("heart-swap-statuses", side([{ name: "MANAPHY", x: 3, y: 3, stats: fast }, { name: "MANAPHY", x: 4, y: 3, stats: fast }]),
    side([{ name: "GENGAR", x: 3, y: 3, skill: "POSSESSION" as any }, { name: "SYLVEON", x: 4, y: 3, skill: "CHARM" }, { name: "MISMAGIUS", x: 2, y: 3, skill: "CURSE" },
      { name: "MAWILE", x: 5, y: 3, skill: "FAKE_TEARS" }])))

  // SACRED_ASH with a COMFEY-holding ally alive; Ho-Oh PvE resurrection of Lugia
  out.push(fight("sacred-ash-comfey", side([{ name: "ARCANINE", x: 3, y: 3, items: ["SACRED_ASH"] }, { name: "COMFEY", x: 4, y: 3 }, { name: "MAGIKARP", x: 2, y: 3, items: ["COMFEY"] }, { name: "MAGIKARP", x: 5, y: 2 }]),
    side([{ name: "GARCHOMP", x: 3, y: 3, stars: 3 }, { name: "GARCHOMP", x: 4, y: 3, stars: 3 }, { name: "TYRANITAR", x: 2, y: 3, stars: 3 }])))
  return out
}
