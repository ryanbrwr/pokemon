import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import { ExpTable } from "../.full-upstream/app/config"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { fight } from "../engine"
import { prepare } from "../preparation"
import { captureSide } from "../replays"
import type { Scenario, Side } from "../types"
import type { TrainingRoom } from "./room"

export function compareEconomy(room: TrainingRoom, player: Player, buyingLevels: boolean, pairs: ReadonlySet<Pkm>) {
  const stage = room.state.stageLevel
  const xp = player.experienceManager.experience
  const level = player.experienceManager.level
  const xpPurchases = Math.ceil(((ExpTable[level] ?? Infinity) - xp) / 4)
  const rule = room.state.specialGameRule
  const canLevel = player.experienceManager.canLevelUp() && xpPurchases >= 1 && xpPurchases <= 2
    && player.money >= xpPurchases * getLevelUpCost(rule) + 2
    && room.getTeamSize(player.board) === getMaxTeamSize(level, rule)
  const incoming = canLevel ? [...player.board.values()]
    .filter(u => u.positionY === 0 && u.canBePlaced && u.doesCountForTeamSize)
    .sort((a, b) => (b.maxHP - a.maxHP) / 24 + b.stars * 4 - a.stars * 4)[0] : undefined
  if (stage < 10 || stage > 25 || player.money < 8 || (!incoming && !(buyingLevels && pairs.size))) return

  const threats = [...room.state.players.values()].filter(p => p.id !== player.id && p.alive && room.getTeamSize(p.board) >= 4)
    .sort((a, b) => (player.opponents.get(a.id) ?? 0) - (player.opponents.get(b.id) ?? 0) || b.life - a.life)
    .slice(0, 2).map(captureSide)
  if (threats.length < 2) return
  const side = captureSide(player)
  const scenario: Scenario = {
    id: "economy", label: "", stage, hp: player.life, gold: player.money, shop: [...player.shop],
    xp, freeRolls: player.shopFreeRolls, additions: [...room.state.additionalPokemons], player: side,
    opponent: threats[0], original: "", weather: "", rule: rule || null, playerWasRed: false
  }
  const matchSeed = stage * 977
  const evaluate = (board: Side) => threats.reduce((sum, opponent, index) =>
    sum + fight(scenario, board, opponent, matchSeed + index, index === 1).hpSwing, 0) / threats.length

  try {
    const current = evaluate(side)
    let xpGain = 0
    if (incoming) {
      const row = incoming.range <= 1 ? 3 : 1
      const x = [3, 4, 2, 5, 1, 6, 0, 7].find(col => !side.units.some(unit => unit.x === col && unit.y === row))
      if (x !== undefined) {
        const next = { ...side, level: level + 1,
          units: side.units.map(unit => unit.id === incoming.id ? { ...unit, x, y: row } : unit) }
        xpGain = evaluate(next) - current
      }
    }
    let rollGain = 0
    if (pairs.size) {
      const seeds = [matchSeed + 201, matchSeed + 581, matchSeed + 931]
      for (const seed of seeds) {
        const roll = { type: "reroll" as const }
        const sample = prepare(scenario, [roll], seed)
        const copy = sample.shop.find(offer => pairs.has(offer.name) && offer.cost <= sample.gold)
        if (!copy) continue
        const next = prepare(scenario, [roll, { type: "buy", index: copy.index }], seed)
        rollGain += (evaluate(next.player) - current) / seeds.length
      }
    }
    if (xpGain >= 4 && xpGain >= rollGain + 3) return "level"
    if (rollGain >= 4 && rollGain >= xpGain + 3) return "roll"
  } catch {
    // The preparation model can lack a special shop effect. Keep the normal game action.
  }
}
