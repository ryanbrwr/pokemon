import { ExpTable, SynergyTiersThresholds } from "../.full-upstream/app/config"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Passive } from "../.full-upstream/app/types/enum/Passive"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { fight } from "../engine"
import { prepare, type Action } from "../preparation"
import { captureSide } from "../replays"
import type { Scenario, Side, Unit } from "../types"
import type { TrainingRoom } from "./room"

export type EconomyDecision = { action: "hold" }
  | { action: "level"; xpPurchases: number }
  | { action: "shop"; buyIndex: number; pokemon: Pkm }
  | { action: "roll"; rollBudget: number }
type Options = { reserve: number; rollBudget: number; pairs: ReadonlySet<Pkm> }
type Candidate = { choice: EconomyDecision; value: number; gain: number; lifeSaves: number }
type Prep = ReturnType<typeof prepare>

const SHOPS = 4
const MAX_REROLLS = 4
const columns = [3, 4, 2, 5, 1, 6, 0, 7]
const canField = (unit: Unit) => unit.name !== Pkm.EGG && unit.passive !== Passive.INANIMATE && !unit.items.includes(Item.GOLD_BOW)
const isMelee = (unit: Unit) => (unit.stats?.range ?? 1) <= 1

function boardPower(lineup: Unit[]) {
  const families = new Map<string, Set<string>>()
  const counts = new Map<string, number>()
  let score = 0
  let melee = 0
  for (const unit of lineup) {
    const stats = unit.stats ?? {}
    score += (stats.maxHP ?? 100) / 37 + ((stats.def ?? 0) + (stats.speDef ?? 0)) / 5
      + (stats.atk ?? 5) / 3 + (unit.stars ?? 1) * 4 + unit.items.length * 2.4
    if (isMelee(unit)) melee++
    const family = PkmFamily[unit.name as Pkm] ?? unit.name
    const seen = families.get(family) ?? new Set<string>()
    for (const type of unit.types ?? []) {
      if (seen.has(type)) continue
      seen.add(type)
      counts.set(type, (counts.get(type) ?? 0) + 1)
    }
    families.set(family, seen)
  }
  for (const [type, count] of counts) {
    const tiers = SynergyTiersThresholds[type as Synergy] ?? []
    score += tiers.filter(threshold => count >= threshold).length * 5 + count * 0.18
  }
  if (!melee || melee === lineup.length) score -= 3
  return score
}

// Compare economic actions using the same deployment rule, including free
// bench swaps available when holding. Keep existing field positions intact.
function deployedBoards(side: Side, capacity: number, limit = 1): { side: Side; power: number }[] {
  let lineup = side.units.filter(unit => unit.y > 0 && canField(unit))
  const bench = side.units.filter(unit => unit.y === 0 && canField(unit))
  const singleChange = (lineup: Unit[], enabled: boolean) => {
    const additions = bench.filter(unit => !lineup.includes(unit))
    return additions.flatMap(unit => {
      if (lineup.length < capacity) return [lineup.concat(unit)]
      if (!enabled) return []
      return lineup.map((_, i) => lineup.map((old, j) => j === i ? unit : old))
    })
  }
  while (lineup.length + 1 < capacity) {
    const addition = singleChange(lineup, false)
      .map(units => ({ units, power: boardPower(units) })).sort((a, b) => b.power - a.power)[0]
    if (!addition) break
    lineup = addition.units
  }
  const candidates = [lineup, ...singleChange(lineup, true)]
    .map(units => ({ units, power: boardPower(units) }))
    .sort((a, b) => b.power - a.power).slice(0, limit)

  return candidates.map(({ units, power }) => {
    const unmanaged = side.units.filter(unit => unit.y > 0 && !canField(unit))
    const occupied = new Set([...unmanaged, ...units.filter(unit => unit.y > 0)].map(unit => unit.y * 8 + unit.x))
    const deployed = units.map(unit => {
      if (unit.y > 0) return unit
      const preferred = isMelee(unit) ? [3, 2, 1] : [1, 2, 3]
      const position = preferred.flatMap(y => columns.map(x => y * 8 + x)).find(index => !occupied.has(index))
      if (position === undefined) throw new Error("No combat square is available")
      occupied.add(position)
      return { ...unit, x: position % 8, y: Math.floor(position / 8) }
    })
    // Leave units not selected on the bench. A few effects inspect bench
    // species and items, though the battle engine does not field those units.
    const activeIds = new Set([...unmanaged, ...deployed].map(unit => unit.id))
    const remaining = side.units.filter(unit => !activeIds.has(unit.id)).map((unit, x) => ({ ...unit, y: 0, x }))
    return { side: { ...side, units: [...unmanaged, ...deployed, ...remaining] }, power }
  })
}

function identitySeed(text: string) {
  let hash = 2166136261
  for (const char of text) hash = Math.imul(hash ^ char.charCodeAt(0), 16777619)
  return hash >>> 0
}

function bestPurchase(state: Prep, scenario: Scenario, actions: Action[], seed: number,
  bank: number, basePower: number, pairs: ReadonlySet<Pkm>) {
  const legal = new Set(state.legalActions.flatMap(action => action.type === "buy" ? [action.index] : []))
  const candidates = state.shop.filter(offer => legal.has(offer.index) && offer.name !== Pkm.DEFAULT && state.gold - offer.cost >= bank)
    .sort((a, b) => Number(pairs.has(b.name)) - Number(pairs.has(a.name)) || b.cost - a.cost)
    .slice(0, 3)
  let best: { offer: Prep["shop"][number]; state: Prep; board: Side; power: number } | undefined
  for (const offer of candidates) {
    try {
      const purchased = prepare(scenario, [...actions, { type: "buy", index: offer.index }], seed)
      const plan = deployedBoards(purchased.player, purchased.capacity)[0]
      if (plan.power >= basePower + 0.7 && (!best || plan.power > best.power)) {
        best = { offer, state: purchased, board: plan.side, power: plan.power }
      }
    } catch {
      // Continue if the reconstructed pool cannot provide this purchase.
    }
  }
  return best
}

export function searchEconomy(room: TrainingRoom, player: Player, options: Options): EconomyDecision | undefined {
  const stage = room.state.stageLevel
  const rule = room.state.specialGameRule
  const level = player.experienceManager.level
  const xp = player.experienceManager.experience
  const xpPurchases = Math.ceil(((ExpTable[level] ?? Infinity) - xp) / 4)
  const cash = player.money
  const xpCost = getLevelUpCost(rule)
  const capacity = getMaxTeamSize(level, rule)
  const leveledCapacity = getMaxTeamSize(level + 1, rule)
  const closeToElimination = player.life <= Math.ceil(stage / 2) + 10
  const canLevel = player.experienceManager.canLevelUp() && xpPurchases > 0 && xpPurchases <= 8
    && leveledCapacity > capacity && cash >= xpPurchases * xpCost
    && room.getTeamSize(player.board) === capacity
    && [...player.board.values()].some(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)
  const rollCount = Math.max(0, Math.min(Math.floor(options.rollBudget), MAX_REROLLS, player.shopFreeRolls + cash))
  if (stage < 12 || stage in PVEStages || player.money < 4 || room.getTeamSize(player.board) < 4 ||
      !canLevel && !(rollCount > 0 && (closeToElimination || options.pairs.size > 0))) return
  const opponents = [...room.state.players.values()]
    .filter(enemy => enemy.id !== player.id && enemy.alive && room.getTeamSize(enemy.board) >= 3)
    .sort((a, b) => (player.opponents.get(a.id) ?? 0) - (player.opponents.get(b.id) ?? 0) || b.life - a.life)
    .map(enemy => {
      const side = captureSide(enemy)
      return { ...side, items: [], units: side.units.filter(unit => unit.y > 0) }
    })
  if (!opponents.length) return
  const original = captureSide(player)
  const scenario: Scenario = {
    id: "economy-counterfactual", label: "", stage, hp: player.life, gold: cash, player: original, opponent: opponents[0],
    shop: [...player.shop], xp, freeRolls: player.shopFreeRolls, additions: [...room.state.additionalPokemons],
    original: "", weather: "", rule: rule || null, playerWasRed: false
  }
  // The real bag and unseen benches are private. Approximate competition with
  // every visible board, then use each chosen opponent separately in combat.
  const shopScenario = { ...scenario, opponent: { ...opponents[0], units: opponents.flatMap(side => side.units) } }
  const seed = identitySeed(player.id + ":" + stage)
  const cases = opponents.slice(0, 2).flatMap((opponent, index) => [false, true].map(red => ({
    opponent, red, seed: (seed ^ (0x96c4b99b + index * 401)) >>> 0
  })))
  const goldFloor = closeToElimination ? 0 : Math.max(0, Math.min(cash, options.reserve))
  const evaluate = (side: Side) => cases.map(sample => fight(scenario, side, sample.opponent, sample.seed, sample.red).hpSwing)
  const utility = (swing: number) => swing - (swing <= -player.life ? 22 : 0) - (swing < 0 && player.life + swing <= 8 ? 3 : 0)
  const remainingInterest = (gold: number) => Math.min(5, Math.floor(gold / 10))
  const spendPenalty = (gold: number, isXP: boolean) => (closeToElimination ? 0.1 : isXP ? 0.22 : 0.38) * (cash - gold)
    + (closeToElimination || rule === "BLOOD_MONEY" ? 0 : 1.35 * (remainingInterest(cash) - remainingInterest(gold)))
  try {
    const initial = deployedBoards(original, capacity)[0]
    const before = evaluate(initial.side)
    const candidates: Candidate[] = []
    const compare = (choice: EconomyDecision, trials: { side: Side; gold: number }[]) => {
      let gain = 0
      let penalty = 0
      let lifeSaves = 0
      for (const trial of trials) {
        const after = trial.side === initial.side ? before : evaluate(trial.side)
        for (const [i, swing] of after.entries()) {
          gain += utility(swing) - utility(before[i])
          lifeSaves += Number(swing > -player.life && before[i] <= -player.life) - Number(swing <= -player.life && before[i] > -player.life)
        }
        penalty += spendPenalty(trial.gold, choice.action === "level")
      }
      gain /= trials.length * before.length
      candidates.push({ choice, value: gain - penalty / trials.length, gain, lifeSaves })
    }
    if (canLevel && cash - xpPurchases * xpCost >= (closeToElimination ? 0 : Math.min(3, goldFloor))) {
      const lifted = { ...original, level: level + 1 }
      const after = deployedBoards(lifted, leveledCapacity, 2)
      for (const lineup of after) compare({ action: "level", xpPurchases }, [{
        side: lineup.side, gold: cash - xpPurchases * xpCost
      }])
    }
    const hasShop = scenario.shop.some(name => name !== Pkm.DEFAULT && cash - getBuyPrice(name as Pkm, rule) >= goldFloor)
    if (hasShop) {
      const current = prepare(shopScenario, [], seed)
      const known = bestPurchase(current, shopScenario, [], seed, goldFloor, initial.power, options.pairs)
      if (known) compare({ action: "shop", buyIndex: known.offer.index, pokemon: known.offer.name }, [{
        side: known.board, gold: known.state.gold
      }])
    }
    if (rollCount && (closeToElimination || options.pairs.size > 0) &&
        (cash - goldFloor >= 3 || player.shopFreeRolls > 0)) {
      const trials = Array.from({ length: SHOPS }, (_, path) => {
        const shopSeed = (seed ^ (0x18f7b9 + path * 25931)) >>> 0
        const actions: Action[] = []
        let gold = cash
        let free = player.shopFreeRolls
        for (let i = 0; i < rollCount && (free > 0 || gold - goldFloor > 1); i++) {
          actions.push({ type: "reroll" })
          const shop = prepare(shopScenario, actions, shopSeed)
          gold = shop.gold
          free = shop.freeRolls
          const hit = bestPurchase(shop, shopScenario, actions, shopSeed, goldFloor, initial.power, options.pairs)
          if (hit) return { side: hit.board, gold: hit.state.gold }
        }
        return { side: initial.side, gold }
      })
      if (trials.some(trial => trial.side !== initial.side)) compare({ action: "roll", rollBudget: rollCount }, trials)
    }
    const best = candidates.sort((a, b) => b.value - a.value)[0]
    if (best && best.value >= 2 && best.gain >= 3 && best.lifeSaves >= 0) return best.choice
    // Delay an expensive commitment only when these sampled boards indicate
    // low current risk. Weak or volatile boards keep the fallback policy.
    const safe = before.every(swing => swing >= 0) || !closeToElimination && before.filter(swing => swing > 0).length > before.length / 2
    if (safe && !closeToElimination && (canLevel || candidates.length > 0)) return { action: "hold" }
  } catch {
    // Some item and special game interactions require full room state.
  }
}
