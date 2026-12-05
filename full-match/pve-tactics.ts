import { TownEncounters } from "../.full-upstream/app/types/enum/TownEncounter"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { applyMove, fight } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"

const baseColumns = [3, 4, 2, 5, 1, 6, 0, 7]
const strength = (unit: Unit) => (unit.stats?.maxHP ?? 0) / 27 + (unit.stars ?? 1) * 5 + unit.items.length * 6

/** Use the published neutral encounter before settling on a formation. */
export function prepareNeutralEncounter(room: TrainingRoom, player: Player) {
  const { stageLevel: stage, shinyEncounter, townEncounter, specialGameRule } = room.state
  const neutral = PVEStages[stage]
  if (!neutral || stage < 9) return false
  const side = captureSide(player)
  const field = side.units.filter(unit => unit.y > 0)
  if (field.length < 3) return false
  const npcBoard = PokemonFactory.makePveBoard(neutral, shinyEncounter,
    townEncounter === TownEncounters.MAROWAK || player.atlasManager.unlockedNodes.has("marowak"))
  const enemy = captureSide({ name: "Neutral encounter", board: npcBoard })
  const scenario: Scenario = {
    id: "pve-formation", label: "", stage, hp: player.life, gold: player.money,
    xp: 0, freeRolls: 0, shop: [], additions: [], player: side, opponent: enemy,
    original: "", weather: "", rule: specialGameRule || null, playerWasRed: false
  }
  const seeds = [stage * 7823 + 13, stage * 7823 + 443]
  const score = (lineup: Side) => seeds.reduce((wins, seed) =>
    wins + Number(fight(scenario, lineup, enemy, seed, false, "pve").outcome === "win"), 0)
  let high = score(side)
  if (high === seeds.length) return true
  const layouts: Side[] = [
    { ...side, units: side.units.map(unit => unit.y > 0 ? { ...unit, x: 7 - unit.x } : unit) },
    ...[-2, 2].map(offset => ({ ...side, units: side.units.map(unit => unit.y > 0
      ? { ...unit, x: (unit.x + offset + 8) % 8 } : unit) }))
  ]
  const carries = field.filter(unit => (unit.stats?.range ?? 1) > 1).sort((a, b) => strength(b) - strength(a))
  if (carries.length) for (const x of [0, 7]) layouts.push(applyMove(side, { unit: carries[0].id, x, y: 1 }))
  const outgoing = field.filter(unit => unit.items.length === 0 && player.board.get(unit.id)?.canBeBenched)
    .sort((a, b) => strength(a) - strength(b))
  const bench = side.units.filter(unit => unit.y === 0 && player.board.get(unit.id)?.canBePlaced &&
    player.board.get(unit.id)?.doesCountForTeamSize).sort((a, b) => strength(b) - strength(a)).slice(0, 2)
  for (const unit of bench) {
    const sameRole = outgoing.find(other => ((unit.stats?.range ?? 1) > 1) === ((other.stats?.range ?? 1) > 1))
    if (sameRole) layouts.push(applyMove(side, { unit: unit.id, x: sameRole.x, y: sameRole.y }))
  }
  let best = side
  for (const layout of layouts) {
    const wins = score(layout)
    if (wins > high) {
      best = layout
      high = wins
      if (wins === seeds.length) break
    }
  }
  // Keep the live board in place when the two samples see no additional win.
  if (best === side) return true
  const client = room.fakeClient(player.id)
  const entering = best.units.find(unit => unit.y > 0 && player.board.get(unit.id)?.positionY === 0)
  const leaving = best.units.find(unit => unit.y === 0 && (player.board.get(unit.id)?.positionY ?? 0) > 0)
  if (entering && leaving) {
    const position = player.board.get(leaving.id)!
    room.move(client, entering.id, position.positionX, position.positionY)
    if (player.board.get(entering.id)?.positionY === 0) return true
  }
  const layout = best.units.filter(unit => unit.y > 0).sort((a, b) => baseColumns.indexOf(a.x) - baseColumns.indexOf(b.x))
  for (const desired of layout) {
    const unit = player.board.get(desired.id)
    if (unit && (unit.positionX !== desired.x || unit.positionY !== desired.y)) room.move(client, unit.id, desired.x, desired.y)
  }
  return true
}
