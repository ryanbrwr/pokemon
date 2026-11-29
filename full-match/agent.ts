import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { OnBuyPokemonCommand, OnDragDropCombineCommand, OnLevelUpCommand, OnSellPokemonCommand, OnShopRerollCommand } from "../.full-upstream/app/rooms/commands/game-commands"
import { Pkm, PkmFamily, PkmDuos } from "../.full-upstream/app/types/enum/Pokemon"
import { Item, ItemComponents, ItemRecipe, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { Rarity, Stat } from "../.full-upstream/app/types/enum/Game"
import { ExpTable, ItemStats, SynergyTiersThresholds } from "../.full-upstream/app/config"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { canSell } from "../.full-upstream/app/core/pokemon-entity"
import { getFreeSpaceOnBench, getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { EvolutionManager } from "../.full-upstream/app/core/evolution-logic/evolution-manager"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import type { Action, TrainingRoom } from "./room"
import { baselinePolicy, type Policy } from "./policy"
import { spendingState, type SpendingIntent } from "./spending-search"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import { compareEconomy } from "./economy-search"
import { searchEconomy } from "./economy-counterfactual"
import { lateCombatEvaluator, testItemHolder } from "./late-combat"
import { eliteArchetype } from "./elite-archetype"
import { lineupProgression } from "./lineup-progression"
import { chooseRoleAwareDraft, roleProfile } from "./draft-fit"
import { deployLineup } from "./deploy-lineup"
import { fittedBoardStrength } from "./board-rating"
import { measuredHolderValue, measuredItemValue, runCraftPlanner, useItemRound } from "./craft-planner"
import { boardKnown, boardValue, type Piece } from "./board-model"
import unitMeasured from "./benchmark/unit-effects.json"
import unitMeasuredSecond from "./benchmark/unit-effects-2.json"
import unitMeasuredShared from "./benchmark/unit-effects-3.json"
import { planLateHorizon } from "./late-horizon"
import { chooseTraitRewardHolder } from "./trait-reward"
import { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"

export type Plan = { traits: Synergy[]; reserve: number; leveling: string; pick: number; style: string; shopPriorities?: Pkm[]; verticalTarget?: { trait: Synergy; tier: number } }
const family = (name: Pkm) => PkmFamily[name] ?? name
const itemValues: Partial<Record<Item, number>> = {
  [Item.CHOICE_SPECS]: 9, [Item.MAX_ELIXIR]: 7, [Item.SHELL_BELL]: 6, [Item.SOUL_DEW]: 6,
  [Item.ROCKY_HELMET]: 6, [Item.ASSAULT_VEST]: 6, [Item.KINGS_ROCK]: 7, [Item.WONDER_BOX]: 7,
  [Item.MUSCLE_BAND]: 5, [Item.WIDE_LENS]: 4, [Item.MAGNET]: 1
}
const itemTraits: Partial<Record<Item, Synergy>> = SynergyGivenByItem
const traitRecipes = Object.entries(ItemRecipe).flatMap(([name, parts]) => parts?.length === 2 && itemTraits[name as Item]
  ? [{ name: name as Item, a: parts[0], b: parts[1] }] : [])
const recipes = Object.entries(ItemRecipe).flatMap(([name, parts]) => parts?.length === 2 && !SynergyGivenByItem[name]
  ? [{ name: name as Item, a: parts[0], b: parts[1] }] : [])
const components: readonly Item[] = ItemComponents
const unholdable: readonly Item[] = UnholdableItems

function itemValue(item: Item) {
  const stats = ItemStats[item] ?? {}
  return itemValues[item] ?? (2.4 + (stats[Stat.AP] ?? 0) / 25 + (stats[Stat.HP] ?? 0) / 40
    + (stats[Stat.ATK] ?? 0) / 4 + (stats[Stat.PP] ?? 0) / 16 + (stats[Stat.SPEED] ?? 0) / 22)
}

const measuredSeats = new WeakSet<Player>()

export function carouselItemValue(item: Item, player: Player, plan: Plan) {
  if (measuredSeats.has(player)) {
    const measured = measuredItemValue(item, player)
    if (measured !== undefined) return measured
  }
  const trait = (SynergyGivenByItem as Partial<Record<Item, Synergy>>)[item]
  const held = new Set([...player.items, ...[...player.board.values()].flatMap(unit => [...unit.items])])
  let value = itemValue(item)
  for (const recipe of recipes) {
    const other = item === recipe.a ? recipe.b : item === recipe.b ? recipe.a : undefined
    if (other && held.has(other)) value = Math.max(value, itemValue(recipe.name) - itemValue(other) / 2)
  }
  if (trait) {
    const count = player.synergies.get(trait) ?? 0
    if (SynergyTiersThresholds[trait]?.includes(count + 1)) value += 6
    else if (plan.traits.includes(trait)) value += 2
  }
  return value
}

// Measured change in fight win rate from fielding this unit, from single-substitution tests. The weight is set per seat.
const unitRounds = [(unitMeasured as { value: Record<string, number> }).value, (unitMeasuredSecond as { value: Record<string, number> }).value,
  (unitMeasuredShared as { value: Record<string, number> }).value]
let unitValues = unitRounds[0]
let measuredUnitWeight = 0
const measuredUnit = (name: string) => measuredUnitWeight ? measuredUnitWeight * 50 * (unitValues[name] ?? 0) : 0

function unitPower(unit: Pokemon) {
  return measuredUnit(unit.name) + unit.maxHP / 34 + unit.atk / 3 + unit.stars * 4.0 + unit.speed / 32 + (unit.def + unit.speDef) / 5
    + [...unit.items].reduce((sum, item) => sum + itemValue(item) * 0.8, 0)
    + (unit.rarity === Rarity.LEGENDARY ? 3 : unit.rarity === Rarity.UNIQUE ? 1.5 : 0)
}

function lineupScore(team: Pokemon[], plan: Plan, policy: Readonly<Policy>) {
  const families = new Map<Pkm, Set<Synergy>>()
  const counters = new Map<Synergy, number>()
  let power = 0
  let melee = 0
  for (const unit of team) {
    power += unitPower(unit)
    if (unit.range <= 1) melee++
    const name = family(unit.name)
    const known = families.get(name) ?? new Set<Synergy>()
    for (const type of unit.types) if (!known.has(type)) {
      counters.set(type, (counters.get(type) ?? 0) + 1)
      known.add(type)
    }
    families.set(name, known)
  }
  for (const [trait, count] of counters) {
    const thresholds = SynergyTiersThresholds[trait] ?? []
    const tier = thresholds.filter(threshold => count >= threshold).length
    const value = trait === Synergy.WATER ? 1.7 : policy.traitValue - 0.2
    const depth = policy.lineupProgression ? (tier ? 0.58 + Number(tier >= 2) * 1.62 + Math.max(0, tier - 2) * 2.2 : 0) : tier
    power += depth * value + Math.min(4, count) * (plan.traits.includes(trait) ? 0.8 : 0.22)
    const focus = plan.verticalTarget
    if (focus?.trait === trait && thresholds.includes(focus.tier)) {
      const realized = thresholds.filter(threshold => threshold <= Math.min(focus.tier, count)).length
      const focusValue = Math.max(4, value)
      power += focusValue * (Math.max(0, realized - 1) * 0.55 + (count >= focus.tier ? 0.22 : count + 1 === focus.tier ? 0.17 : 0))
    }
  }
  if (team.length >= 3 && (melee === 0 || melee === team.length)) power -= 3.5
  if (policy.roleLineup && team.length >= 4) {
    const roles = team.map(roleProfile)
    const [front, supportFront = 0] = roles.map(role => role.tank).sort((a, b) => b - a)
    const [carry, backup = 0] = roles.map(role => role.damage).sort((a, b) => b - a)
    const utility = roles.reduce((sum, role) => sum + role.support, 0)
    power += (0.47 * front + 0.32 * supportFront + 0.64 * carry + 0.3 * backup +
      Math.min(9, utility) * 0.5) * policy.roleLineup
  }
  if (policy.fittedLineup && team.length >= 5) {
    const matchedSwaps = policy.fittedLineup === 3
    power += fittedBoardStrength(team, counters, matchedSwaps) * (policy.fittedLineup === 2 ? 24 : 12)
  }
  return power
}

function selectTeam(owned: Pokemon[], slots: number, plan: Plan, policy: Readonly<Policy>, lookAhead: boolean) {
  const pinned = policy.legalFormation
    ? owned.filter(unit => unit.positionY > 0 && !unit.canBeBenched && unit.doesCountForTeamSize).slice(0, slots) : []
  const pool = pinned.concat(owned.filter(unit => unit.canBePlaced && unit.doesCountForTeamSize && !pinned.includes(unit))
    .sort((a, b) => unitPower(b) - unitPower(a)).slice(0, 15 - pinned.length))
  let team: Pokemon[] = [...pinned]
  while (team.length < slots && team.length < pool.length) {
    const best = pool.filter(unit => !team.includes(unit))
      .map(unit => ({ unit, value: lineupScore([...team, unit], plan, policy) }))
      .sort((a, b) => b.value - a.value)[0]
    team.push(best.unit)
  }
  for (let pass = 0; pass < 2; pass++) {
    let improvement = lineupScore(team, plan, policy)
    let next = team
    for (const unit of pool.filter(unit => !team.includes(unit))) for (let i = 0; i < team.length; i++) {
      if (pinned.includes(team[i])) continue
      const candidate = team.map((p, index) => index === i ? unit : p)
      const value = lineupScore(candidate, plan, policy)
      if (value > improvement) { next = candidate; improvement = value }
    }
    if (next === team) break
    team = next
  }
  if (!lookAhead || team.length < 5 || pool.length - team.length < 2) return team

  // A single swap can temporarily break two synergies. Keep the best
  // intermediate swaps long enough to evaluate the next joint change.
  const intermediates: { team: Pokemon[]; entering: Pokemon; value: number }[] = []
  const bench = pool.filter(unit => !team.includes(unit))
  for (const incoming of bench) {
    for (let slot = 0; slot < team.length; slot++) {
      if (!team[slot].canBeBenched) continue
      const candidate = team.map((unit, i) => i === slot ? incoming : unit)
      intermediates.push({ team: candidate, entering: incoming, value: lineupScore(candidate, plan, policy) })
    }
  }
  intermediates.sort((a, b) => b.value - a.value)
  let best = team
  let value = lineupScore(best, plan, policy)
  for (const intermediate of intermediates.slice(0, 4)) {
    for (const incoming of bench) {
      if (incoming === intermediate.entering) continue
      for (let slot = 0; slot < intermediate.team.length; slot++) {
        const outgoing = intermediate.team[slot]
        if (outgoing === intermediate.entering || !outgoing.canBeBenched) continue
        const candidate = intermediate.team.map((unit, i) => i === slot ? incoming : unit)
        const score = lineupScore(candidate, plan, policy)
        if (score > value) {
          best = candidate
          value = score
        }
      }
    }
  }
  return best
}

/** Craft's own end-of-preparation lineup: choose the team, field it, melee in front. */
/**
 * After the rules have fielded a team, let the fitted board model swap a benched unit in when it predicts a clearly
 * better whole board. A swap is scored the way the model's data was measured: the incoming unit takes the outgoing
 * unit's square, or a free square in its own row (melee in front, ranged at the back).
 */
const boardModelMargins = [Infinity, 3, 1.5, 0.5]
export function refineLineup(room: TrainingRoom, p: Player, policy: Readonly<Policy>) {
  const margin = boardModelMargins[policy.boardModel]
  if (!(margin < Infinity)) return 0
  const client = room.fakeClient(p.id)
  const stage = room.state.stageLevel
  let made = 0
  for (let pass = 0; pass < 2; pass++) {
    const all = [...p.board.values()]
    const fielded = all.filter(unit => unit.positionY > 0)
    const piece = (unit: Pokemon, x = unit.positionX, y = unit.positionY): Piece => ({ name: unit.name, stars: unit.stars, x, y, items: [...unit.items.values()] })
    const board = fielded.map(unit => piece(unit))
    if (fielded.length < 3 || !boardKnown(board)) return made
    const current = boardValue(board, stage)
    const bench = all.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize && unit.name !== Pkm.DITTO &&
      !fielded.some(other => other.name === unit.name)).sort((a, b) => unitPower(b) - unitPower(a)).slice(0, 4)
    let best: { incoming: Pokemon; outgoing: Pokemon; x: number; y: number; gain: number } | undefined
    for (const incoming of bench) for (const [index, outgoing] of fielded.entries()) {
      if (!outgoing.canBeBenched || !outgoing.doesCountForTeamSize) continue
      const y = incoming.range <= 1 ? 3 : 1
      const taken = new Set(fielded.filter(unit => unit !== outgoing && unit.positionY === y).map(unit => unit.positionX))
      const x = outgoing.positionY === y ? outgoing.positionX : [3, 4, 2, 5, 1, 6, 0, 7].find(column => !taken.has(column))
      if (x === undefined) continue
      const next = board.map((unit, slot) => slot === index ? piece(incoming, x, y) : unit)
      if (!boardKnown(next)) continue
      const gain = boardValue(next, stage) - current
      if (gain >= margin && (!best || gain > best.gain)) best = { incoming, outgoing, x, y, gain }
    }
    if (!best) return made
    room.move(client, best.incoming.id, best.outgoing.positionX, best.outgoing.positionY)
    if (best.incoming.positionY === 0) return made
    if (best.incoming.positionX !== best.x || best.incoming.positionY !== best.y) room.move(client, best.incoming.id, best.x, best.y)
    made++
  }
  return made
}

export function deployCraftLineup(room: TrainingRoom, p: Player, plan: Plan, policy: Readonly<Policy> = baselinePolicy) {
  measuredUnitWeight = policy.unitTable
  unitValues = unitRounds[policy.unitRound]
  const client = room.fakeClient(p.id)
  const owned = () => [...p.board.values()]
  const cap = getMaxTeamSize(p.experienceManager.level, room.state.specialGameRule)
  const picks = selectTeam(owned(), cap, plan, policy, room.state.stageLevel >= 16 && policy.lateLineup > 0)
  const columns = plan.style === "spread" ? [1, 6, 3, 4, 0, 7, 2, 5] : [3, 4, 2, 5, 1, 6, 0, 7]
  picks.sort((a, b) => unitPower(b) - unitPower(a))
  if (policy.legalFormation) { deployLineup(room, p, picks, columns, plan.style === "front" ? 2 : 1); refineLineup(room, p, policy); return }
  const rows = new Map<number, number>()
  for (const unit of picks) {
    const y = unit.range === 1 ? 3 : plan.style === "front" ? 2 : 1
    const offset = rows.get(y) ?? 0
    rows.set(y, offset + 1)
    const x = columns[offset % 8]
    if (unit.positionX === x && unit.positionY === y) continue
    if (unit.positionY === 0 && !p.getPokemonAt(x, y) && room.getTeamSize(p.board) >= cap) {
      const replace = owned().find(u => u.positionY > 0 && !picks.includes(u) && u.canBeBenched)
      if (replace) room.move(client, unit.id, replace.positionX, replace.positionY)
    }
    room.move(client, unit.id, x, y)
  }
  refineLineup(room, p, policy)
}

export function playPrep(room: TrainingRoom, p: Player, plan: Plan, policy: Readonly<Policy> = baselinePolicy, spending: SpendingIntent = "craft", rosterMenu?: readonly Action[]) {
  let rosterAction: Action | undefined
  if (policy.itemTable) measuredSeats.add(p)
  useItemRound(policy.itemTable)
  measuredUnitWeight = policy.unitTable
  unitValues = unitRounds[policy.unitRound]
  const stage = room.state.stageLevel
  const rule = room.state.specialGameRule
  const client = room.fakeClient(p.id)
  const owned = () => [...p.board.values()]
  const cap = () => getMaxTeamSize(p.experienceManager.level, rule)
  const disciplinedMarket = policy.marketDiscipline > 0 && stage >= 14
  const lateLineup = stage >= 16 ? policy.lateLineup : 0
  const horizonMode = policy.lateHorizon
  const strictHorizon = horizonMode >= 2
  const teamLevel = p.experienceManager.level
  const horizonMarket = horizonMode === 1 && stage >= 16 || horizonMode === 2 && teamLevel >= 8 && stage >= 20 ||
    horizonMode === 3 && teamLevel >= 7 && stage >= 18
  const closeToLosing = p.life < policy.healthToRollDown
  const previous = p.history.at(-1)
  const losing = previous?.result === "DEFEAT" && p.streak >= 1
  const lateMidgame = policy.tempoRepair > 0 && stage >= 16 && stage <= 23
  const recent = lateMidgame ? [...p.history].slice(-3) : []
  const needsTempo = lateMidgame && (p.life <= 40 || p.life < 65 && (losing || recent.filter(round => round.result === "DEFEAT").length >= 2))
  const saveForNine = policy.saveForNine === 1 && stage >= 20 && p.experienceManager.level === 8
    && p.life >= 43 && !losing && room.getTeamSize(p.board) >= cap()
    && owned().some(unit => unit.positionY === 0 && unit.canBePlaced && unit.stars >= 2)
  const xpToNine = (ExpTable[8] ?? 72) - p.experienceManager.experience
  const active = () => owned().filter(unit => unit.positionY > 0 && unit.doesCountForTeamSize)
  const archetype = policy.eliteArchetypes ? eliteArchetype(stage, owned()) : undefined
  const bankForNine = policy.lateBank > 0 && stage >= 19 && p.experienceManager.level === 8
    && active().length >= cap() && p.life >= [0, 51, 43, 33][policy.lateBank]
    && (lateLineup !== 2 || !losing || p.life >= 60)
    && (!policy.tempoRepair || (stage >= 22 && p.life >= 62 && !needsTempo &&
      recent.filter(round => round.result === "WIN").length >= 2 &&
      owned().some(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize &&
        (unit.stars >= 2 || unit.rarity === Rarity.LEGENDARY))))
  const normalHold = bankForNine ? Math.max(0, Math.min(70, xpToNine)) : saveForNine ? Math.max(0, Math.min(70, xpToNine)) : stage <= policy.freeSpendUntil || closeToLosing ? 0 : stage >= 19
    ? Math.max(policy.lateReserve, Math.floor(plan.reserve / 4))
    : stage >= 9 && p.life >= 57 && !losing ? Math.max(policy.healthyReserve, Math.min(50, plan.reserve + policy.healthyReserve - 20))
    : Math.max(policy.earlyReserve, Math.min(29, plan.reserve + policy.earlyReserve - 10))
  let hold = needsTempo ? Math.min(normalHold, p.life <= 30 ? 0 : 8) : normalHold
  const getCopy = (name: Pkm) => name === Pkm.DEFAULT ? null : PokemonFactory.createPokemonFromName(name)
  const count = (name: Pkm) => owned().filter(p => p.name === name).length
  const evolves = (candidate: Pokemon) => candidate.evolutionRule?.type === EvolutionRuleType.COUNT
    && EvolutionManager.canEvolveIfGettingOne(candidate, p)
  const preferredFamilies = () => {
    const active = owned().filter(u => u.positionY > 0).sort((a, b) => unitPower(b) - unitPower(a))
    return new Set(active.slice(0, stage < 12 ? 4 : 5).map(unit => family(unit.name)))
  }
  const desirability = (unit: Pokemon) => {
    const copies = count(unit.name)
    const matching = [...unit.types].filter(type => plan.traits.includes(type)).length
    const activePeers = owned().filter(other => other.positionY > 0 && family(other.name) !== family(unit.name))
      .filter(other => [...unit.types].some(type => other.types.has(type))).length
    // A unit worth more once evolved is worth collecting now.
    const future = unit.evolution && unit.evolution !== Pkm.DEFAULT ? Math.max(0, measuredUnit(unit.evolution) - measuredUnit(unit.name)) * 0.5 : 0
    return unitPower(unit) + future + (evolves(unit) ? 25 : copies ? policy.pairValue : 0) + matching * 1.8
      + (archetype?.candidate(unit.name) ?? 0) * 1.6
      + Math.min(activePeers, 5) * 1.5 + (preferredFamilies().has(family(unit.name)) ? 2.5 : 0)
      - (stage >= 11 && unit.rarity === Rarity.COMMON && !copies ? 6 : 0)
  }
  const market = stage >= 18 ? Math.max(policy.lateMarket, lateLineup === 2 ? 1 : 0) : 0
  const remainingUpgrade = (unit: Pokemon) => unit.hasEvolution && count(unit.name) >= 2
  const improvement = (units: Pokemon[]) => {
    const field = active()
    if (!field.length || !units.length) return 0
    const base = lineupScore(field, plan, policy)
    const replaceable = field.filter(unit => unit.canBeBenched).sort((a, b) => unitPower(a) - unitPower(b))
    const slots = Math.max(0, field.length + units.length - cap())
    let best = -Infinity
    for (const unit of replaceable) {
      const removed = slots ? [unit, ...replaceable.filter(other => other !== unit)].slice(0, slots) : []
      if (removed.length !== slots) continue
      const next = field.filter(other => !removed.includes(other)).concat(units)
      best = Math.max(best, lineupScore(next, plan, policy) - base)
    }
    return Number.isFinite(best) ? best : 0
  }
  let progression: ReturnType<typeof lineupProgression>
  let progressionPurchases = new Map<Pkm, number>()
  const budgetInvestments = (plan: ReturnType<typeof lineupProgression>) => {
    progression = plan
    progressionPurchases = new Map([...plan?.desired ?? []].map(([name, total]) => [name, total - count(name)]))
  }
  const freeBench = () => getFreeSpaceOnBench(p.board)
  const focusedFamilies = new Set((plan.shopPriorities ?? []).map(family))
  const followsVertical = (unit: Pokemon) => !!plan.verticalTarget &&
    (unit.types.has(plan.verticalTarget.trait) || focusedFamilies.has(family(unit.name)))
  const highRarity = (unit: Pokemon) => unit.rarity === Rarity.EPIC || unit.rarity === Rarity.ULTRA
  const forecastUpgrade = (unit: Pokemon) => {
    if (unit.evolutionRule.type !== EvolutionRuleType.COUNT || !unit.hasEvolution || unit.evolution === Pkm.DEFAULT) return
    const successor = getCopy(unit.evolution)
    if (!successor) return
    const stock = owned().filter(entry => entry.name === unit.name && !entry.items.has(Item.EVIOLITE))
    const consumed = stock.filter(entry => entry.positionY > 0)
    const ordered = [...consumed, ...stock.filter(entry => entry.positionY === 0)]
    for (const entry of ordered) for (const item of entry.items) {
      if (successor.items.size >= 3 || components.includes(item)) continue
      successor.items.add(item)
      const added = itemTraits[item]
      if (added) successor.types.add(added)
    }
    const field = active()
    const after = [...field.filter(entry => !consumed.includes(entry)), successor]
    const value = consumed.length
      ? lineupScore(after, plan, policy) - lineupScore(field, plan, policy)
      : improvement([successor])
    return { needed: unit.evolutionRule.numberRequired - stock.length, value }
  }
  const pivotValue = (unit: Pokemon) => {
    const current = improvement([unit])
    if (strictHorizon) {
      const future = highRarity(unit) ? forecastUpgrade(unit) : undefined
      const shortage = Math.max(0, (future?.needed ?? 1) - 1)
      return future ? Math.max(current, future.value * (shortage === 0 ? 0.90 : shortage === 1 ? 0.52 : 0.26) - shortage * 1.8) : current
    }
    if (!highRarity(unit) || !unit.hasEvolution || unit.evolution === Pkm.DEFAULT || unit.evolutionRule.type !== EvolutionRuleType.COUNT) return current
    const successor = getCopy(unit.evolution)
    if (!successor) return current
    const stock = owned().filter(owned => owned.name === unit.name && !owned.items.has(Item.EVIOLITE))
    const carrier = stock.find(owned => owned.positionY > 0 && owned.items.size > 0)
    if (carrier) for (const item of carrier.items) successor.items.add(item)
    const shortage = Math.max(0, unit.evolutionRule.numberRequired - stock.length - 1)
    return Math.max(current, improvement([successor]) * (shortage === 0 ? 0.90 : shortage === 1 ? 0.52 : 0.26) - shortage * 1.8)
  }
  const sellSpare = () => {
    const emptyBench = freeBench()
    const sale = owned().filter(unit => unit.positionY === 0 && canSell(unit.name, rule) && unit.items.size === 0)
      .filter(unit => unit.name !== Pkm.DITTO && !progression?.protected.has(unit.name) && (market
        ? !remainingUpgrade(unit) && unit.rarity !== Rarity.LEGENDARY
        : !active().some(other => family(other.name) === family(unit.name))))
      .filter(unit => emptyBench === 0 || !followsVertical(unit))
      .filter(unit => !horizonMarket || !highRarity(unit) || count(unit.name) < 2 || pivotValue(unit) <= 3)
      .filter(unit => unit.stars === 1 || stage >= 18 && owned().some(other => other.positionY > 0 && unitPower(other) >= unitPower(unit) + 5))
      .sort((a, b) => desirability(a) + (followsVertical(a) ? 18 : 0) -
        desirability(b) - (followsVertical(b) ? 18 : 0))[0]
    if (!sale) return
    if (rosterMenu) rosterAction = rosterMenu.find(action => action.type === "sell" && action.id === sale.id)
    else room.dispatcher.dispatch(new OnSellPokemonCommand(), { client, pokemonId: sale.id })
  }

  if (!rosterMenu) for (const choice of [...p.choices]) {
    const size = choice.pokemons.length || choice.items.length
    if (!size) continue
    if (freeBench() <= (choice.pokemons.length ? 1 : 0)) sellSpare()
    const scored = Array.from({ length: size }, (_, index) => {
      const name = choice.pokemons[index]
      const options = name ? (name in PkmDuos ? PkmDuos[name] : [name]) : []
      const units = options.flatMap(name => {
        const unit = getCopy(name as Pkm)
        return unit ? [unit] : []
      })
      const draftLate = policy.lateDraft && stage >= 19 && units.length
      const value = (draftLate ? improvement(units) : units.reduce((sum, unit) => sum + desirability(unit), 0))
        + (choice.items[index] ? (policy.itemTable ? measuredItemValue(choice.items[index], p) : undefined) ?? itemValue(choice.items[index]) : 0)
      return { index, value, units }
    }).filter(({ index }) => (choice.costs[index] ?? 0) <= p.money)
    scored.sort((a, b) => b.value - a.value)
    let selected = (policy.lateDraft && stage >= 19 && choice.pokemons.length
      ? scored[0] : scored.find(entry => entry.index === plan.pick)) ?? scored[0]
    const roleDraft = policy.draftRoles && (choice.type === "legendary" || choice.type === "unique")
    const fitsBench = ({ units }: { units: Pokemon[] }) => units.length <= freeBench() || !!units[0] && evolves(units[0])
    if (roleDraft) {
      const experience = p.experienceManager
      const xpGap = (ExpTable[experience.level] ?? Infinity) - experience.experience
      const canUseNextSlot = experience.canLevelUp() && getMaxTeamSize(experience.level + 1, rule) > cap()
        && p.money + 16 >= Math.ceil(Math.max(0, xpGap - 4) / 4) * 4
      const roleIndex = chooseRoleAwareDraft(p, cap(), scored, canUseNextSlot)
      selected = scored.find(entry => entry.index === roleIndex) ?? selected
      if (selected && !fitsBench(selected)) sellSpare()
      if (selected && !fitsBench(selected)) {
        const fitting = scored.filter(fitsBench)
        const fallback = chooseRoleAwareDraft(p, cap(), fitting, canUseNextSlot)
        selected = fitting.find(entry => entry.index === fallback) ?? fitting[0]
      }
    }
    if (policy.lateCombat && choice.type === "legendary" && selected) {
      const check = lateCombatEvaluator(room, p)
      if (check) {
        const baseline = check.score(check.board)
        const alternatives = scored.filter(entry => entry.units.length > 0 && (!roleDraft || fitsBench(entry))).map(entry => {
          const lineup = selectTeam(owned().concat(entry.units), cap(), plan, policy, true)
          const rows = [0, 0, 0, 0]
          const columns = [3, 4, 2, 5, 1, 6, 0, 7]
          const board = { ...check.board, units: lineup.sort((a, b) => unitPower(b) - unitPower(a)).map(unit => {
            const y = unit.range <= 1 ? 3 : 1
            const id = unit.id
            const existing = check.board.units.find(candidate => candidate.id === id)
            return { ...existing, id, name: unit.name, items: [...unit.items], y, x: columns[rows[y]++ % 8] }
          }) }
          const trial = check.score(board)
          const delta = trial && baseline && trial.reduce((total, value, i) => total + value - baseline[i], 0) / trial.length
          return { entry, delta }
        })
        const original = alternatives.find(option => option.entry === selected)?.delta
        if (original !== undefined) {
          const better = alternatives.filter(option => option.delta !== undefined && option.delta >= original + 3)
            .sort((a, b) => b.delta! - a.delta!)[0]
          if (better) selected = better.entry
        }
      }
    }
    if (selected) {
      const name = choice.pokemons[selected.index]
      if (policy.lateDraft && stage >= 19 && name in PkmDuos && freeBench() < 2) sellSpare()
      room.pickChoice(p.id, choice.id, selected.index)
    }
    plan.pick = -1
  }

  const goal = stage < 4 ? 3 : stage < 7 + policy.levelPace ? 4 : stage < 10 + policy.levelPace ? 5
    : stage < 13 + policy.levelPace ? 6 : stage < 18 + policy.levelPace ? 7 : stage < policy.levelNineStage ? 8 : 9
  const desired = saveForNine || bankForNine ? 9 : Math.min(9, goal + (plan.leveling === "push" && stage >= 9 && stage < 18 ? 1 : 0))
  const buyXp = () => room.dispatcher.dispatch(new OnLevelUpCommand(), p.id)
  const baseShop = () => [...p.shop].map((name, index) => ({ index, unit: getCopy(name) }))
    .filter((offer): offer is { index: number; unit: Pokemon } => !!offer.unit)
  const buyAvailable = (onlyUpgrades: boolean) => {
    let hit = false
    const target = (name: Pkm) => (progressionPurchases.get(name) ?? 0) > 0
    const offers = baseShop().map(offer => {
      const pivot = horizonMarket && !onlyUpgrades && !evolves(offer.unit) ? pivotValue(offer.unit) : 0
      return { ...offer, pivot, value: desirability(offer.unit) + (plan.shopPriorities?.includes(offer.unit.name) ? 5 : 0)
        + (target(offer.unit.name) ? 18 : 0) + (pivot > 2 ? Math.min(15, pivot) : 0) }
    }).sort((a, b) => b.value - a.value)
    for (const { index, unit, value, pivot } of offers) {
      if (p.shop[index] !== unit.name) continue
      const upgrade = evolves(unit)
      const copies = count(unit.name)
      const cost = getBuyPrice(unit.name, rule)
      const starting = owned().filter(unit => unit.canBePlaced).length < cap()
      if (p.money < cost || (onlyUpgrades && !upgrade)) continue
      if (!upgrade && !starting && p.money - cost < hold) continue
      const activeFamily = owned().some(other => other.positionY > 0 && family(other.name) === family(unit.name))
      if (plan.verticalTarget && unit.stars === 1 && !starting && !upgrade && !activeFamily &&
        !followsVertical(unit) && improvement([unit]) < 4) continue
      const isPriority = plan.shopPriorities?.includes(unit.name) ?? false
      if (disciplinedMarket && !upgrade && !starting && !activeFamily && !followsVertical(unit) &&
        !target(unit.name) && unit.name !== Pkm.DITTO) {
        const immediate = improvement([unit])
        const buildsStrongPair = copies > 0 && unit.evolutionRule.type === EvolutionRuleType.COUNT &&
          unit.hasEvolution && pivotValue(unit) >= 2.5
        const threshold = policy.marketDiscipline === 1 ? 2 : 3.5
        if (!buildsStrongPair && immediate < threshold) continue
      }
      const investment = target(unit.name) || horizonMarket && pivot >= (highRarity(unit) ? 4 : 6)
      if (strictHorizon && horizonMarket && !investment && !upgrade && !starting && !activeFamily && !isPriority && unit.stars === 1) continue
      if (horizonMarket && !investment && !upgrade && !starting && value < 23 && !activeFamily) continue
      const realPivot = !upgrade && !starting && !activeFamily && !copies && (market || progression || horizonMarket)
        ? improvement([unit]) : -Infinity
      if (progression && !investment && !upgrade && !starting && !activeFamily && !copies && realPivot < 4) continue
      if (market && !investment && !upgrade && !starting && !activeFamily && !copies
        && realPivot + (archetype?.candidate(unit.name) ?? 0) < (market === 2 ? 2 : -2)) continue
      const addsBreakpoint = [...unit.types].some(type => SynergyTiersThresholds[type]?.includes((p.synergies.get(type) ?? 0) + 1))
      if (!investment && !upgrade && !starting && !activeFamily && !copies && !isPriority
        && !addsBreakpoint && value < (stage <= 6 ? 11 : 17)) continue
      if (!investment && !upgrade && !starting && stage >= 8 && stage < 18 && !activeFamily && !addsBreakpoint && !copies && !isPriority
        && (unit.rarity === Rarity.COMMON || unit.rarity === Rarity.UNCOMMON)) continue
      if (!upgrade && freeBench() < 2 && (starting || copies || value >= 17)) {
        sellSpare()
        if (rosterAction) break
      }
      if (freeBench() <= 1 && !upgrade && !starting && !copies && (freeBench() === 0 || !investment && realPivot < 2)) continue
      const qualityHit = strictHorizon && horizonMarket && (realPivot >= 4 ||
        upgrade && (activeFamily || (forecastUpgrade(unit)?.value ?? 0) >= 4))
      if (rosterMenu) {
        rosterAction = rosterMenu.find(action => action.type === "buy" && action.index === index)
        if (rosterAction) break
        continue
      }
      room.dispatcher.dispatch(new OnBuyPokemonCommand(), { playerId: p.id, index })
      if (p.shop[index] !== unit.name) {
        if (target(unit.name)) progressionPurchases.set(unit.name, progressionPurchases.get(unit.name)! - 1)
        if (qualityHit) hit = true
      }
    }
    return hit
  }
  if (rosterMenu) {
    buyAvailable(true)
    if (!rosterAction) buyAvailable(false)
    if (rosterAction) return rosterAction
    if (freeBench() < 2) sellSpare()
    if (rosterAction) return rosterAction
    const picks = selectTeam(owned(), cap(), plan, policy, lateLineup > 0)
    for (const unit of picks) {
      if (unit.positionY > 0) continue
      const field = rosterMenu.find(action => action.type === "switch" && action.id === unit.id) ??
        rosterMenu.find(action => action.type === "move" && action.id === unit.id && action.y! > 0)
      if (field) return field
    }
    return
  }

  const refreshProgression = () => {
    const level = p.experienceManager.level
    const gap = (ExpTable[level] ?? Infinity) - p.experienceManager.experience
    const canLevel = p.experienceManager.canLevelUp()
    const xpNow = canLevel ? Math.ceil(gap / 4) * 4 : undefined
    const useNextSlot = canLevel && (level < desired || policy.lineupProgression === 2 && stage >= 14)
    const lineup = selectTeam(owned(), cap(), plan, policy, false)
    return lineupProgression({
      lineup, owned: owned(), slots: cap(), nextSlots: useNextSlot ? getMaxTeamSize(level + 1, rule) : undefined,
      stage, hp: p.life, cash: p.money, reserve: hold, levelCost: xpNow,
      nextLevelCost: canLevel ? Math.ceil(Math.max(0, gap - 2) / 4) * 4 : undefined,
      nextIncome: 5 + Math.min(5, Math.floor(p.money / 10)),
      offers: baseShop().map(({ unit }) => ({ unit, cost: getBuyPrice(unit.name, rule) })),
      copy: getCopy, score: team => lineupScore(team, plan, policy)
    })
  }
  buyAvailable(true)
  if (policy.lineupProgression) {
    budgetInvestments(refreshProgression())
    if (policy.lineupProgression === 2 && !losing && progression) hold = Math.max(hold, progression.saveForSlot)
  }
  const pacingGap = (ExpTable[teamLevel] ?? Infinity) - p.experienceManager.experience
  const protectEightTiming = horizonMode === 3 && teamLevel === 7 && stage >= 17 && p.experienceManager.canLevelUp() &&
    p.money - Math.ceil(pacingGap / 4) * 4 >= 2 && owned().filter(unit => unit.canBePlaced).length >= cap()
  const horizon = (() => {
    if (!horizonMarket || protectEightTiming) return
    const field = active()
    const level = p.experienceManager.level
    const gap = (ExpTable[level] ?? Infinity) - p.experienceManager.experience
    const canLevel = p.experienceManager.canLevelUp() && getMaxTeamSize(level + 1, rule) > cap()
    const current = lineupScore(field, plan, policy)
    const fieldFamilies = new Set(field.map(unit => family(unit.name)))
    const prospects = owned().filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize &&
      !fieldFamilies.has(family(unit.name)))
    const slotGain = canLevel ? prospects.reduce((best, unit) => Math.max(best, lineupScore(field.concat(unit), plan, policy) - current), 0) : 0
    const weakSpots = field.filter(unit => unit.stars === 1 && !highRarity(unit) && unit.rarity !== Rarity.LEGENDARY).length
    const targets = [...new Map(owned().map(unit => [unit.name, unit])).values()].flatMap(unit => {
      if (strictHorizon) {
        const future = forecastUpgrade(unit)
        return future && future.needed >= 1 && future.needed <= 2 && future.value >= 3
          ? [{ rarity: unit.rarity, needed: future.needed, value: future.value, price: getBuyPrice(unit.name, rule) }] : []
      }
      const evolution = unit.hasEvolution && unit.evolutionRule.type === EvolutionRuleType.COUNT
        ? getCopy(unit.evolution) : null
      if (!evolution || unit.evolutionRule.type !== EvolutionRuleType.COUNT) return []
      const needed = unit.evolutionRule.numberRequired - owned().filter(
        other => other.name === unit.name && !other.items.has(Item.EVIOLITE)).length
      if (needed < 1 || needed > 2) return []
      const holder = field.find(other => other.name === unit.name && other.items.size > 0)
      if (holder) for (const item of holder.items) evolution.items.add(item)
      const value = improvement([evolution])
      return value >= 3 ? [{ rarity: unit.rarity, needed, value, price: getBuyPrice(unit.name, rule) }] : []
    })
    const coins = p.items.filter(item => item === Item.GIMMIGHOUL_COIN).length
    const amulets = p.items.filter(item => item === Item.AMULET_COIN).length + owned().filter(unit => unit.items.has(Item.AMULET_COIN)).length
    const redScales = p.items.filter(item => item === Item.RED_SCALE).length
    return planLateHorizon({
      stage, hp: p.life, cash: p.money, reserve: hold, level, xpGap: gap, canLevel,
      fielded: field.length, losses: [...p.history].slice(-3).filter(entry => entry.result === "DEFEAT").length,
      rollBudget: stage >= 19 ? policy.lateRolls : policy.midRolls, freeRolls: p.shopFreeRolls,
      income: bank => 5 + redScales * 5 + (rule === SpecialGameRule.BLOOD_MONEY ? 0 : Math.max(0, Math.min(5 + coins - amulets, Math.floor(bank / 10)))),
      slotValue: slotGain * 0.69 + (canLevel && level === 7 && stage <= 20 ? 2.5 : 0),
      marketNeed: Math.min(10, weakSpots * 2 + Number(field.filter(unit => highRarity(unit)).length < 2) * 3), targets
    })
  })()
  if (horizon) hold = horizon.reserve
  const wantsLevel = protectEightTiming || p.experienceManager.level < desired ||
    policy.lineupProgression === 2 && Boolean(progression?.fieldNextSlot) && stage >= 14
  const fieldPairs = policy.economySearch ? new Set(owned().filter(unit => unit.positionY > 0 &&
    count(unit.name) >= 2 && evolves(unit)).map(unit => unit.name)) : new Set<Pkm>()
  const economy = policy.economySearch === 1 ? compareEconomy(room, p, wantsLevel, fieldPairs) : undefined
  // Resolve the intervention after free upgrades and drafts, using the live shop and board.
  let intervention: ReturnType<typeof searchEconomy>
  if (spending !== "craft") {
    const state = spendingState(room, p)
    if (state.eligible && spending === "bank") intervention = { action: "hold" }
    if (state.eligible && spending === "level" && state.canLevel) {
      const xp = p.experienceManager
      const xpPurchases = Math.ceil((ExpTable[xp.level] - xp.experience) / 4)
      if (p.money >= xpPurchases * getLevelUpCost(rule)) intervention = { action: "level", xpPurchases }
    }
    if (state.eligible && spending === "roll" && state.canRoll) {
      intervention = { action: "roll", rollBudget: Math.min(12, p.shopFreeRolls + p.money) }
    }
  }
  const planned = intervention ?? (policy.economySearch === 2 ? searchEconomy(room, p, {
    pairs: fieldPairs, reserve: hold, rollBudget: stage >= 19 ? policy.lateRolls : policy.midRolls
  }) : undefined)
  if (planned?.action === "level") {
    for (let i = 0; i < planned.xpPurchases; i++) buyXp()
  } else if (planned?.action === "shop") {
    if (p.shop[planned.buyIndex] === planned.pokemon) {
      room.dispatcher.dispatch(new OnBuyPokemonCommand(), { playerId: p.id, index: planned.buyIndex })
    }
  }
  if (!planned && horizon?.action === "level") {
    const purchase = Math.ceil(((ExpTable[p.experienceManager.level] ?? 999) - p.experienceManager.experience) / 4) * 4
    if (purchase > 0 && p.money >= purchase) for (let i = 0; i < purchase / 4; i++) buyXp()
  }
  if (!planned && !horizon && (economy === "level" || wantsLevel && economy !== "roll") &&
    owned().filter(unit => unit.canBePlaced).length >= cap()) {
    const purchase = Math.ceil(((ExpTable[p.experienceManager.level] ?? 999) - p.experienceManager.experience) / 4) * 4
    // A full slot is the priority spike at 10, 13 and 18. Preserve the rest
    // of the leveling budget while waiting for it, instead of rolling it away.
    const cashLeft = protectEightTiming || saveForNine || bankForNine || (stage >= 18 && p.experienceManager.level < 8) ? 2 : stage <= 7 ? 2 : closeToLosing ? 1 : Math.min(hold, stage >= 12 ? policy.xpReserve : Math.max(0, policy.xpReserve - 3))
    if (purchase > 0 && p.money - purchase >= cashLeft) {
      for (let i = 0; i < purchase / 4; i++) buyXp()
    }
  }
  const rollBank = intervention?.action === "roll" ? Math.min(hold, p.life > 35 ? 12 : 4)
    : planned?.action === "roll" ? (p.life <= Math.ceil(stage / 2) + 10 ? 0 : hold)
    : horizon ? horizon.reserve : needsTempo ? hold : economy === "roll" ? Math.max(0, Math.min(hold, p.money - 8)) : stage >= 13 && stage < 20 && p.experienceManager.level < desired && !closeToLosing
    ? Math.max(hold, Math.min(50, Math.ceil(((ExpTable[p.experienceManager.level] ?? 999) - p.experienceManager.experience) / 4) * 4))
    : hold
  const maxRolls = intervention?.action === "hold" ? p.shopFreeRolls
    : planned?.action === "roll" ? planned.rollBudget : planned ? -1
    : horizon?.rolls ?? (stage < 5 ? 0 : closeToLosing ? 25 : stage >= 19 ? policy.lateRolls
      : policy.midRolls + (needsTempo ? 4 : plan.leveling === "roll" ? 3 : 0))
  const disciplinedRolls = (() => {
    if (!disciplinedMarket || planned || horizon || stage < 19 || closeToLosing) return maxRolls
    const field = active()
    const upgrades = new Set(owned().filter(unit => evolves(unit) &&
      (unit.positionY > 0 || pivotValue(unit) >= 4)).map(unit => family(unit.name)))
    const lastFights = [...p.history].slice(-3)
    const stable = p.life >= 48 && lastFights.filter(fight => fight.result === "WIN").length >= 2
    const useXp = wantsLevel && p.experienceManager.canLevelUp() && field.length >= cap() &&
      owned().some(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize &&
        !field.some(other => family(other.name) === family(unit.name)) && (unit.stars >= 2 || highRarity(unit)))
    if (useXp && stable && p.money < (ExpTable[p.experienceManager.level] ?? 0) - p.experienceManager.experience)
      return Math.min(maxRolls, p.shopFreeRolls + 2 + upgrades.size)
    const budget = stable ? 4 + upgrades.size * 3 : 8 + upgrades.size * 3
    return Math.min(maxRolls, p.shopFreeRolls + budget + (policy.marketDiscipline === 1 ? 3 : 0))
  })()
  for (let i = 0; i <= disciplinedRolls; i++) {
    if (planned?.action === "roll") {
      // A learned roll can stabilize with a visible purchase and save a refresh.
      if (i > 0 || (intervention?.action === "roll" && policy.inspectShopBeforeRolling)) {
        const options = baseShop().map(({ unit, index }) => ({
          index, cost: getBuyPrice(unit.name, rule), upgrade: evolves(unit),
          gain: evolves(unit) && (intervention || fieldPairs.has(unit.name)) ? 20 : improvement([unit])
        })).filter(option => option.gain >= 2 && p.money - option.cost >= rollBank)
          .sort((a, b) => b.gain - a.gain)
        if (options.length && (freeBench() > 0 || intervention && options[0].upgrade)) {
          const budgetBefore = p.money
          room.dispatcher.dispatch(new OnBuyPokemonCommand(), { playerId: p.id, index: options[0].index })
          if (p.money < budgetBefore) break
        }
      }
    } else if (buyAvailable(false) && i > 0) break
    const rerollAffordable = intervention?.action === "hold" ? p.shopFreeRolls > 0
      : horizon?.action === "bank" ? p.shopFreeRolls > 0 : planned?.action === "roll" || horizon
      ? p.shopFreeRolls > 0 || p.money > rollBank + 1 : p.money > rollBank + 2
    if (i === disciplinedRolls || !rerollAffordable) break
    const pairs = owned().filter(unit => unit.hasEvolution && count(unit.name) > 1)
    if (!planned && !horizon && stage < 18 && !needsTempo && !closeToLosing && !pairs.length && p.money < 36 && room.getTeamSize(p.board) >= cap()) break
    if (!planned && !horizon && lateLineup === 2 && p.experienceManager.level < 9 && !needsTempo && !losing && !closeToLosing && !p.shopFreeRolls) {
      const visiblePairs = pairs.filter(unit => unit.positionY > 0 && evolves(unit))
      if (visiblePairs.length === 0 && p.money <= (stage < 20 ? 40 : 27)) break
    }
    if (freeBench() <= 1) sellSpare()
    if (freeBench() <= 0) break
    room.dispatcher.dispatch(new OnShopRerollCommand(), p.id)
    if (i === 0 && policy.lineupProgression === 2) budgetInvestments(refreshProgression())
  }

  const ditto = owned().find(unit => unit.name === Pkm.DITTO && unit.positionY === 0)
  if (ditto) {
    const pair = owned().filter(unit => unit.stars === 1 && unit.canBeCloned && count(unit.name) >= 2 && unit.hasEvolution)
      .sort((a, b) => desirability(b) - desirability(a))[0]
    if (pair) room.move(client, ditto.id, pair.positionX, pair.positionY)
  }
  const picks = selectTeam(owned(), cap(), plan, policy, lateLineup > 0)
  const rows = new Map<number, number>()
  const columns = plan.style === "spread" ? [1, 6, 3, 4, 0, 7, 2, 5] : [3, 4, 2, 5, 1, 6, 0, 7]
  picks.sort((a, b) => unitPower(b) - unitPower(a))
  if (policy.legalFormation) deployLineup(room, p, picks, columns, plan.style === "front" ? 2 : 1)
  else for (const unit of picks) {
    const y = unit.range === 1 ? 3 : plan.style === "front" ? 2 : 1
    const offset = rows.get(y) ?? 0
    rows.set(y, offset + 1)
    const x = columns[offset % 8]
    if (unit.positionX === x && unit.positionY === y) continue
    if (unit.positionY === 0 && !p.getPokemonAt(x, y) && room.getTeamSize(p.board) >= cap()) {
      const replace = owned().find(u => u.positionY > 0 && !picks.includes(u) && u.canBeBenched)
      if (replace) room.move(client, unit.id, replace.positionX, replace.positionY)
    }
    room.move(client, unit.id, x, y)
  }
  refineLineup(room, p, policy)

  const tryTraitCraft = stage >= 17 && policy.lateCraft > 0
  const addsTrait = (unit: Pokemon, trait: Synergy) => unit.canHoldItems !== false && !unit.types.has(trait)
    && !active().some(other => family(unit.name) === family(other.name) && other.types.has(trait))
  const stoneGain = (item: Item) => {
    const trait = itemTraits[item]
    if (!tryTraitCraft || !trait || !active().some(unit => unit.items.size < 3 && addsTrait(unit, trait))) return 0
    const current = p.synergies.get(trait) ?? 0
    if (SynergyTiersThresholds[trait]?.includes(current + 1)) return 12
    return policy.lateCraft === 2 && current >= 2 && plan.traits.includes(trait) ? 4 : 0
  }
  const reward = (item: Item) => itemValue(item) + stoneGain(item)
    + ([Item.SOUL_DEW, Item.SHELL_BELL, Item.AQUA_EGG, Item.CHOICE_SPECS].some(preferred => preferred === item) ? policy.carryItems : 0)
  if (policy.craftPlanner) runCraftPlanner(room, p, plan.traits, !!policy.combatCraft, { stack: !!policy.itemStack, meta: !!policy.itemMeta, table: !!policy.itemTable })
  else for (let i = 0; i < 5; i++) {
    const craftable = tryTraitCraft ? recipes.concat(traitRecipes.filter(recipe => stoneGain(recipe.name) > 0)) : recipes
    const recipe = craftable.filter(r => p.items.includes(r.a) && p.items.includes(r.b) && (r.a !== r.b || p.items.filter(item => item === r.a).length >= 2))
      .sort((a, b) => reward(b.name) - reward(a.name))[0]
    if (!recipe) break
    const before = p.items.length
    room.dispatcher.dispatch(new OnDragDropCombineCommand(), { client, detail: { itemA: recipe.a, itemB: recipe.b } })
    if (p.items.length >= before) break
    const trait = itemTraits[recipe.name]
    if (tryTraitCraft && trait) {
      const holder = active().filter(unit => unit.items.size < 3 && addsTrait(unit, trait))
        .sort((a, b) => a.items.size - b.items.size || unitPower(a) - unitPower(b))[0]
      if (holder) room.equip(client, recipe.name, holder.positionX, holder.positionY)
    }
  }
  // A replaced carry must not leave its completed items stranded on the bench.
  const displaced = owned().filter(unit => unit.positionY === 0 && unit.items.size >= 1
    && !picks.includes(unit) && canSell(unit.name, rule))
  for (const unit of displaced) {
    const reclaim = [...unit.items].filter(item => !components.includes(item) && !unholdable.includes(item))
    if (reclaim.length && picks.some(holder => holder.positionY > 0 && holder.items.size < 3)) {
      if (p.items.includes(Item.RECYCLE_TICKET)) room.equip(client, Item.RECYCLE_TICKET, unit.positionX, 0)
      else if (stage >= 14) room.dispatcher.dispatch(new OnSellPokemonCommand(), { client, pokemonId: unit.id })
    }
  }
  let simulatedItem = false
  for (const item of [...p.items].sort((a, b) => reward(b) - reward(a))) {
    if (unholdable.includes(item)) continue
    if (components.includes(item) && ((stage <= policy.componentHoldUntil && p.items.length < 3)
      || policy.craftPlanner && p.life > 40 && stage < 18)) continue
    if (policy.traitRewardFit && itemTraits[item]) {
      const recipient = chooseTraitRewardHolder(p, item, rule, plan.traits)
      if (recipient) room.equip(client, item, recipient.positionX, recipient.positionY)
      continue
    }
    const stats = ItemStats[item] ?? {}
    const tank = (stats[Stat.DEF] ?? 0) + (stats[Stat.SPE_DEF] ?? 0) > 10 || (stats[Stat.HP] ?? 0) >= 60 || item === Item.POKE_DOLL
    const trait = tryTraitCraft ? itemTraits[item] : undefined
    const holders = (tryTraitCraft ? active() : picks).filter(unit => unit.positionY > 0 && unit.items.size < 3
      && (!policy.craftPlanner || unit.canHoldItems) && !unit.items.has(item) && (!trait || addsTrait(unit, trait)))
    const scoreHolder = (unit: Pokemon) => {
      const measured = policy.itemTable ? measuredHolderValue(item, unit, holders) : undefined
      if (measured !== undefined) return measured
      const filled = unit.items.size
      const core = unitPower(unit) + (unit.stars - 1) * 3.5 - (filled === 2 ? 3 : 0)
      return core + (tank ? (unit.range === 1 ? 14 : -7) : (unit.range > 1 ? 12 : 0))
        + (archetype?.holder(unit.name, item) ?? 0) * 3
    }
    holders.sort((a, b) => scoreHolder(b) - scoreHolder(a))
    const simulated = policy.lateCombat && !simulatedItem ? testItemHolder(room, p, item, holders) : undefined
    simulatedItem ||= !!simulated
    const holder = simulated ?? holders[0]
    if (holder) room.equip(client, item, holder.positionX, holder.positionY)
  }
  if (freeBench() < 2) sellSpare()
}
