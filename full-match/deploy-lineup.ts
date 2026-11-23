import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import type { TrainingRoom } from "./room"

export function deployLineup(room: TrainingRoom, player: Player, picks: readonly Pokemon[], columns: number[], rangedRow: number) {
  const client = room.fakeClient(player.id)
  const selected = new Set(picks)
  const heldSquares = new Set<number>()
  function assignSquare(preferred: number, available: (x: number, y: number) => boolean) {
    for (const y of [...new Set([preferred, 2, 3, 1])]) for (const x of columns) {
      if (available(x, y)) return { x, y }
    }
  }

  for (const unit of picks) {
    if (unit.positionY > 0) continue
    // Field the selected roster first. Each swap consumes a unit outside the plan.
    const outgoing = [...player.board.values()].find(other => other.positionY > 0 && other.canBeBenched &&
      other.doesCountForTeamSize && !selected.has(other))
    const square = outgoing ? { x: outgoing.positionX, y: outgoing.positionY }
      : assignSquare(unit.range <= 1 ? 3 : rangedRow, (x, y) => !player.getPokemonAt(x, y))
    if (square) room.move(client, unit.id, square.x, square.y)
  }

  for (const unit of picks) {
    if (unit.positionY === 0) continue
    const square = assignSquare(unit.range <= 1 ? 3 : rangedRow, (x, y) => {
      if (heldSquares.has(x + y * 8)) return false
      const occupant = player.getPokemonAt(x, y)
      return !occupant || occupant === unit || selected.has(occupant)
    })
    if (!square) continue
    if (unit.positionX !== square.x || unit.positionY !== square.y) room.move(client, unit.id, square.x, square.y)
    heldSquares.add(unit.positionX + unit.positionY * 8)
  }
}
