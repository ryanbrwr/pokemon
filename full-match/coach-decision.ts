import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { ExpTable, SynergyTiersThresholds } from "../.full-upstream/app/config"
import { OnItemDroppedEffect } from "../.full-upstream/app/core/effects/effect"
import { ItemEffects } from "../.full-upstream/app/core/effects/items"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { EvolutionManager } from "../.full-upstream/app/core/evolution-logic/evolution-manager"
import { getLevelUpCost } from "../.full-upstream/app/models/colyseus-models/experience-manager"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { Item, ItemComponents, ItemRecipe, UnholdableItems, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { Pkm, PkmDuos, PkmFamily, type PkmDuo } from "../.full-upstream/app/types/enum/Pokemon"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import { applyMove, seededRandom } from "../engine"
import { prepare } from "../preparation"
import type { Unit } from "../types"
import elite from "./benchmark/elite-coach-lineups.json"
import { askCodex } from "./coach.mjs"
import { nameOf, upgradeInShop } from "./mistakes"
import { createCoachProbe } from "./probe"
import { chooseRoleAwareDraft, roleProfile } from "./draft-fit"
import type { TrainingRoom } from "./room"

type Probe = ReturnType<typeof createCoachProbe>
type Comparison = ReturnType<Probe["compare"]>
type Candidate = {
  move: string
  kind: "hold" | "buy" | "deploy" | "level" | "roll" | "equip" | "position" | "draft" | "carousel"
  fallback: number
  evidence?: Record<string, unknown>
}

const family = (name: string) => PkmFamily[name as Pkm] ?? name
const listed = (names: string[]) => names.map(nameOf).join(" or ")
const strength = (unit: Unit) => (unit.stats?.maxHP ?? 0) / 25 + 4 * (unit.stars ?? 1) + 1.5 * unit.items.length
const tacticalValue = (combat: Comparison) => combat ? Math.max(-6, Math.min(7, combat.averageSwingGain * 0.6)) : 0

function rankedReferences(names: string[], items: string[]) {
  const families = new Set(names.map(family))
  return elite.filter(record => record.place <= 4).map(record => {
    const matches = record.units.filter(unit => families.has(family(unit.name))).length
    const itemMatches = record.units.filter(unit => unit.items.some(item => items.includes(item))).length
    return { record, matches, score: matches * 3 + Math.min(2, itemMatches) }
  }).filter(match => match.matches >= 2)
    .sort((a, b) => b.score - a.score || a.record.place - b.record.place || b.record.elo - a.record.elo)
    .slice(0, 3).map(match => match.record)
}

function evolutionTargets(me: Player, room: TrainingRoom) {
  const targets = new Map<Pkm, { name: Pkm; cost: number; impact: "fieldUpgrade" | "cosmogProgress"; carryItems: number }>()
  const units = [...me.board.values()]
  const cosmog = units.find(unit => unit.name === Pkm.COSMOG || unit.name === Pkm.COSMOEM)
  for (const unit of units) {
    const name = family(unit.name) as Pkm
    if (targets.has(name) || unit.name !== name) continue
    const cost = getBuyPrice(name, room.state.specialGameRule)
    const fielded = units.find(other => other.positionY > 0 && other.name === name && !other.items.has(Item.EVIOLITE))
    if (!fielded && (!cosmog || cost > 2)) continue
    const copy = PokemonFactory.createPokemonFromName(name)
    if (copy.evolutionRule.type !== EvolutionRuleType.COUNT || !EvolutionManager.canEvolveIfGettingOne(copy, me)) continue
    targets.set(name, { name, cost, impact: fielded ? "fieldUpgrade" : "cosmogProgress", carryItems: fielded?.items.size ?? 0 })
  }
  return [...targets.values()].sort((a, b) => b.carryItems - a.carryItems || a.cost - b.cost).slice(0, 3)
}

function rollEvidence(probe: Probe, targets: Pkm[], rerolls: number) {
  // Remove only observable copies, then sample an independent next shop. The
  // hidden bench, opponents' shops, and successive pool changes are unknown.
  if (!targets.length) return undefined
  const extraVisible = probe.knownBoards.slice(1).flatMap(side => side.units.filter(unit => unit.y > 0))
  const scenario = { ...probe.scenario, opponent: {
    ...probe.scenario.opponent, units: [...probe.scenario.opponent.units.filter(unit => unit.y > 0), ...extraVisible]
  } }
  try {
    const samples = 24
    let hits = 0
    for (let trial = 0; trial < samples; trial++) {
      const result = prepare(scenario, [{ type: "reroll" }], trial * 997 + scenario.stage)
      if (result.shop.some(offer => targets.includes(offer.name) && offer.cost <= result.gold)) hits++
    }
    return { oneShopHits: hits, samples, estimatedHitByBudget: Math.round(100 * (1 - (1 - hits / samples) ** rerolls)) }
  } catch {
    return undefined
  }
}

function upgradePayoff(probe: Probe, name: Pkm) {
  const { scenario } = probe
  const shop = [...scenario.shop]
  const openSlot = shop.indexOf(Pkm.DEFAULT)
  const index = openSlot >= 0 ? openSlot : 0
  shop[index] = name
  try {
    const next = prepare({ ...scenario, shop }, [{ type: "buy", index }], scenario.stage)
    const upgraded = next.player.units.find(unit => unit.y > 0 && family(unit.name) === family(name) &&
      (unit.stars ?? 1) > Math.max(0, ...scenario.player.units.filter(old => old.y > 0 && family(old.name) === family(name)).map(old => old.stars ?? 1)))
    return upgraded ? { result: upgraded.name, stars: upgraded.stars, combatIfHit: probe.compare(next.player) } : undefined
  } catch {
    return undefined
  }
}

export function coachDecision(room: TrainingRoom) {
  const state = room.observe(false)
  const me = room.state.players.get(room.humanId)!
  const legal = room.legalActions(me)
  const rule = room.state.specialGameRule
  const candidates: Candidate[] = []
  const single = (move: string, reason?: string) => ({ move, reason } as const)
  if (!state.alive || state.gameFinished) return single("Review the match before starting the next one.")
  if (state.phase === "FIGHT") return single("Wait for the fight to finish.")
  if (state.pending) return single("Wait for this round’s shop to open.")

  if (state.phase === "TOWN") {
    const town = state.town!
    if ((town.avatar?.timer ?? 0) > 0) return single("Wait for your carousel turn.")
    for (const action of legal) {
      if (action.type !== "town") continue
      const item = town.items.find(target => target.x === action.x && target.y === action.y)
      const portal = town.portals.find(target => target.x === action.x && target.y === action.y)
      if (item) candidates.push({ kind: "carousel", move: `Take ${nameOf(item.name)} from the carousel.`, fallback: 0,
        evidence: { item: item.name } })
      if (portal) {
        const traits = [...room.state.symbols.values()].filter(symbol => symbol.portalId === portal.id).map(symbol => symbol.synergy)
        candidates.push({ kind: "carousel", move: `Take the ${nameOf(portal.map)} portal.`,
          fallback: traits.reduce((total, trait) => total + (state.player.traits[trait] ?? 0), 0),
          evidence: { map: portal.map, traits } })
      }
    }
    return candidates.length ? { candidates, state: { stage: state.stage, player: state.player, town } }
      : single("Wait for the carousel to finish.")
  }

  const { gold, level, xp, active, capacity, recent } = state.player
  const interestCap = rule === "BLOOD_MONEY" ? 0 : Math.max(0, 5 + me.items.filter(item => item === Item.GIMMIGHOUL_COIN).length -
    me.items.filter(item => item === Item.AMULET_COIN).length -
    [...me.board.values()].filter(unit => unit.items.has(Item.AMULET_COIN)).length)
  const hold: Candidate = { kind: "hold", move: "Hold your gold this round.", fallback: 0 }
  candidates.push(hold)

  const buyActions = legal.filter(action => action.type === "buy")
  const upgrades = [...new Map(buyActions.flatMap(action => {
    const upgrade = upgradeInShop(room, me, action.index!)
    return upgrade ? [[upgrade.name, upgrade] as const] : []
  })).values()]
  if (upgrades.length === 1 && !state.player.choices?.length) {
    const upgrade = upgrades[0]
    return single(`Buy ${nameOf(upgrade.name)} for ${upgrade.cost}g to upgrade your fielded ${nameOf(upgrade.unit)}.`,
      "The copy is already in your shop and completes a fielded evolution.")
  }
  const isPve = state.stage in PVEStages
  const probe = createCoachProbe(room, !isPve)
  const current = probe.side.units.filter(unit => unit.y > 0)
  const liveUnits = new Map([...me.board.values()].map(unit => [unit.id, unit]))
  const activeFamilies = new Set(current.map(unit => family(unit.name)))
  const gates = (traits: readonly string[]) => traits.filter(trait =>
    (SynergyTiersThresholds[trait as keyof typeof SynergyTiersThresholds] ?? []).includes((state.player.traits[trait] ?? 0) + 1))
  const bench = probe.side.units.filter(unit => unit.y === 0 && liveUnits.get(unit.id)?.canBePlaced && liveUnits.get(unit.id)?.doesCountForTeamSize)
  const position = (unit: Unit) => (unit.stats?.range ?? 1) > 1 ? 1 : 3
  const stage = state.stage
  const pvpBaseline = isPve ? undefined : probe.baseline
  const recentLosses = recent?.filter(result => result.result === "DEFEAT").length ?? 0
  const pressured = state.player.hp <= Math.ceil(stage / 2) + capacity + 5 ||
    (state.player.hp <= 42 && (recentLosses >= 2 || pvpBaseline?.wins === 0))
  const nextLevelCost = Math.ceil(((ExpTable[level] ?? Infinity) - (xp ?? 0)) / 4) * getLevelUpCost(rule)
  const canFillNow = active < capacity
  const canBuySlot = legal.some(action => action.type === "xp") && nextLevelCost > 0 && nextLevelCost <= gold! &&
    getMaxTeamSize(level + 1, rule) > capacity
  const fieldScore = (unit: Unit) => strength(unit) + (activeFamilies.has(family(unit.name)) ? 0 : gates(unit.types ?? []).length * 5)
  const savedNextIncome = 5 + Math.min(interestCap, Math.floor(gold! / 10)) + 5 * me.items.filter(item => item === Item.RED_SCALE).length
  const costNextPrep = Math.ceil(Math.max(0, (ExpTable[level] ?? Infinity) - (xp ?? 0) - 2) / 4) * getLevelUpCost(rule)
  if (active === capacity && nextLevelCost > gold! && costNextPrep <= gold! + savedNextIncome &&
      me.experienceManager.canLevelUp() && getMaxTeamSize(level + 1, rule) > capacity) {
    const newSlot = (name: Pkm, traits: readonly string[], cost: number) => ({
      unit: name, activatedTraits: activeFamilies.has(family(name)) ? [] : gates(traits), cost
    })
    const additions = bench.map(unit => newSlot(unit.name as Pkm, unit.types ?? [], 0))
    if (me.shopLocked) {
      const locked = state.player.shop!.filter(offer => offer.name !== Pkm.DEFAULT)
      const benchSpace = probe.side.units.filter(unit => unit.y === 0).length < 8
      if (benchSpace) additions.push(...locked.map(offer => newSlot(offer.name, offer.traits, offer.cost)))
    }
    const target = additions.filter(option => option.activatedTraits.length > 0 && costNextPrep + option.cost <= gold! + savedNextIncome)
      .sort((a, b) => b.activatedTraits.length - a.activatedTraits.length || a.cost - b.cost)[0]
    if (target) {
      hold.move = `Save your gold for level ${level + 1} and ${nameOf(target.unit)}.`
      hold.evidence = { target, nextLevelCost, costNextPrep, savedNextIncome, nextPrepGoldEstimate: gold! + savedNextIncome,
        survivalRisk: pressured }
      hold.fallback = pressured ? 3 : 2
    }
  }

  if (canFillNow || canBuySlot) {
    for (const unit of bench.sort((a, b) => fieldScore(b) - fieldScore(a)).slice(0, 3)) {
      const next = probe.deploy(unit, position(unit), level + (canFillNow ? 0 : 1))
      if (!next) continue
      const cost = canFillNow ? 0 : nextLevelCost
      const combat = isPve ? undefined : probe.compare(next.board)
      const activatedTraits = activeFamilies.has(family(unit.name)) ? [] : gates(unit.types ?? [])
      const name = nameOf(unit.name)
      const row = position(unit) === 1 ? "back" : "front"
      candidates.push({ kind: canFillNow ? "deploy" : "level",
        move: canFillNow ? `Field ${name} in the ${row} row.` : `Spend ${cost}g to reach level ${level + 1} and field ${name} in the ${row} row.`,
        fallback: (canFillNow ? 12 : 2 - cost / (pressured ? 14 : 7)) + fieldScore(unit) / 9 + tacticalValue(combat),
        evidence: { unit: unit.name, stars: unit.stars, activatedTraits, cost, goldAfter: gold! - cost, combat } })
    }
  }

  for (const action of buyActions) {
    const offer = state.player.shop![action.index!]
    const upgrade = upgrades.find(candidate => candidate.name === offer.name)
    const matchingUnits = probe.side.units.filter(unit => family(unit.name) === family(offer.name))
    const activatedTraits = activeFamilies.has(family(offer.name)) ? [] : gates(offer.traits)
    if (!upgrade && !matchingUnits.length && !activatedTraits.length && !canFillNow) continue
    candidates.push({ kind: "buy", move: `Buy ${nameOf(offer.name)} for ${offer.cost}g.`,
      fallback: upgrade ? 18 - offer.cost / 4 : (canFillNow ? 2 : -2) + 0.8 * matchingUnits.length + activatedTraits.length - offer.cost / 5,
      evidence: { unit: offer.name, cost: offer.cost, goldAfter: gold! - offer.cost, upgrade: upgrade?.unit,
        matchingUnits: matchingUnits.map(unit => ({ name: unit.name, stars: unit.stars, fielded: unit.y > 0 })), activatedTraits } })
  }

  const targets = evolutionTargets(me, room)
  const freeRolls = me.shopFreeRolls
  if (legal.some(action => action.type === "reroll")) {
    if (freeRolls > 0) candidates.push({ kind: "roll", move: "Use one free reroll.", fallback: 2,
      evidence: { freeRolls } })
    if (stage >= 8 && targets.length) {
      const reserve = pressured ? 0 : Math.min(interestCap * 10, Math.floor(gold! / 10) * 10)
      const affordable = targets.filter(target => gold! - reserve - target.cost >= 1)
      if (affordable.length) {
        const names = affordable.map(target => target.name)
        const maxCopyCost = Math.max(...affordable.map(target => target.cost))
        const budget = Math.min(pressured ? 12 : 6, gold! - reserve - maxCopyCost)
        const odds = rollEvidence(probe, names, budget + freeRolls)
        const payoff = affordable.map(target => ({ ...target, ...(target.impact === "fieldUpgrade" ? upgradePayoff(probe, target.name) : {}) }))
        const progressOnly = affordable.every(target => target.impact === "cosmogProgress")
        candidates.push({ kind: "roll",
          move: progressOnly
            ? `Spend up to ${budget}g rerolling for ${listed(names)} to advance your Cosmog line.`
            : `Spend up to ${budget}g rerolling for ${listed(names)}, stopping at the first upgrade.`,
          fallback: (pressured ? 4 : -2) + Math.min(2, affordable.length) + (odds?.oneShopHits ?? 0) / 6,
          evidence: { targets: names, rerollBudget: budget, goldReservedForPurchase: maxCopyCost, reserve, freeRolls, odds, payoff } })
      }
    } else if (!isPve && stage >= 12 && pressured && gold! >= 10 && !canBuySlot) {
      candidates.push({ kind: "roll", move: "Spend up to 8g rerolling for an immediate board upgrade.",
        fallback: 3, evidence: { rerollBudget: 8, why: "Low HP and no affordable extra slot or targeted pair" } })
    }
  }

  const draftRecommendations = new Map<string, number>()
  for (const choice of state.player.choices ?? []) {
    if (choice.type !== "unique" && choice.type !== "legendary") continue
    const options = legal.filter(action => action.type === "choice" && action.id === choice.id).flatMap(action => {
      const index = action.index!
      const pokemon = choice.pokemon[index]
      if (!pokemon) return []
      const units = (PkmDuos[pokemon as PkmDuo] ?? [pokemon as Pkm]).map(name => PokemonFactory.createPokemonFromName(name))
      return [{ index, units }]
    })
    const winner = chooseRoleAwareDraft(me, capacity, options, canBuySlot)
    if (winner !== undefined) draftRecommendations.set(choice.id, winner)
  }
  for (const action of legal) {
    if (action.type !== "choice") continue
    const choice = state.player.choices?.find(choice => choice.id === action.id)
    const pokemon = choice?.pokemon[action.index!]
    const item = choice?.items[action.index!]
    const pick = pokemon ?? item
    if (!pick) continue
    const units = pokemon ? (PkmDuos[pokemon as PkmDuo] ?? [pokemon as Pkm]).map(name => {
      const unit = getPokemonData(name)
      const role = choice?.type === "legendary" || choice?.type === "unique"
        ? roleProfile(PokemonFactory.createPokemonFromName(name)) : undefined
      return { name, hp: unit.hp, pp: unit.pp, range: unit.range, stars: unit.stars, skill: unit.skill,
        roleFit: role ? { frontline: Math.round(role.tank), carry: Math.round(role.damage), support: Math.round(role.support) } : undefined,
        passive: unit.passive, traits: unit.types, activeTraitBreakpoints: activeFamilies.has(family(name)) ? [] : gates(unit.types) }
    }) : []
    const fit = units.some(unit => activeFamilies.has(family(unit.name)))
    const optionsCost = choice?.costs[action.index!] ?? 0
    const improvesRoles = draftRecommendations.get(action.id!) === action.index
    candidates.push({ kind: "draft", move: `Pick ${nameOf(pick)}${optionsCost ? ` for ${optionsCost}g` : ""}.`,
      fallback: 2 + (fit ? 3 : 0) + (optionsCost === 0 ? 1 : 0) + (improvesRoles ? 7 : 0) +
        units.reduce((score, unit) => score + unit.activeTraitBreakpoints.length * 2, 0),
      evidence: { pokemon, units, item, cost: optionsCost, sameFamily: fit, improvesRoles, choice: choice?.type } })
  }

  {
    // Only recommend ordinary equipment. Recipes are included when both
    // components are loose in inventory and the live combine action is legal.
    const held = new Map<Item, readonly Item[]>([...new Set(me.items)].map(item => [item, []]))
    for (const [name, recipe] of Object.entries(ItemRecipe)) {
      if (recipe?.length === 2 && !held.has(name as Item) && legal.some(action => action.type === "combine" &&
        action.item === recipe[0] && action.other === recipe[1])) held.set(name as Item, recipe)
    }
    const items = [...held].filter(([item]) => !ItemComponents.includes(item) &&
      !(UnholdableItems as readonly Item[]).includes(item) && !(item in SynergyGivenByItem) &&
      !ItemEffects[item]?.some(effect => effect instanceof OnItemDroppedEffect)).slice(0, 4)
    for (const [item, recipe] of items) {
      const eligible = current.filter(unit => {
        const live = liveUnits.get(unit.id)
        return live?.canHoldItems && unit.items.length < 3 && !unit.items.includes(item) &&
          live.evolutionRule.type !== EvolutionRuleType.ITEM &&
          !PassiveEffects[live.passive]?.some(effect => effect instanceof OnItemDroppedEffect)
      })
      const assignments = eligible.map(unit => {
        const combat = pvpBaseline && probe.compare({ ...probe.side, units: probe.side.units.map(other => other.id === unit.id
          ? { ...other, items: [...other.items, item] } : other) })
        return { unit, combat }
      }).sort((a, b) => tacticalValue(b.combat) - tacticalValue(a.combat) || strength(b.unit) - strength(a.unit))
      const [best, ...other] = assignments
      if (!best) continue
      const alternateRole = other.find(candidate => ((candidate.unit.stats?.range ?? 1) > 1) !== ((best.unit.stats?.range ?? 1) > 1))
      const recommendations = pvpBaseline ? assignments.slice(0, 3) : [best, alternateRole ?? other[0]].filter(Boolean)
      for (const { unit, combat } of recommendations) {
        const move = recipe.length ? `Make ${nameOf(item)} and put it on ${nameOf(unit.name)}.` : `Put ${nameOf(item)} on ${nameOf(unit.name)}.`
        candidates.push({ kind: "equip", move,
          fallback: (combat?.worse ?? 0) > 1 ? -4 : tacticalValue(combat) - (recipe.length ? 3 : 2),
          evidence: { item, consumedComponents: recipe, unit: unit.name, stars: unit.stars, combat } })
      }
    }
  }
  if (pvpBaseline) {
    for (const unit of current.filter(unit => unit.y >= 2 && (unit.stats?.range ?? 1) > 1)
      .sort((a, b) => strength(b) - strength(a)).slice(0, 2)) {
      const y = unit.y - 1
      if (current.some(other => other.x === unit.x && other.y === y)) continue
      const combat = probe.compare(applyMove(probe.side, { unit: unit.id, x: unit.x, y }))
      if (!combat || combat.improved < 3 || combat.averageSwingGain < 2 || combat.worse > 1) continue
      candidates.push({ kind: "position", move: `Move ${nameOf(unit.name)} one row back in column ${unit.x + 1}.`,
        fallback: tacticalValue(combat) + 1, evidence: { unit: unit.name, combat } })
    }
  }

  if (candidates.length === 1) return single(hold.move, reasonFor(hold))
  const board = state.player.board.map(unit => {
    const live = liveUnits.get(unit.id!)
    return { ...unit, skill: live?.skill, maxPP: live?.maxPP, maxHP: live?.maxHP, evolutionStacks: live?.stacks }
  })
  return { candidates, state: { stage, isPve, rule, player: { ...state.player, board }, projectedInterestCap: interestCap,
    pressured, baselineAgainstVisibleBoards: pvpBaseline, eliteFinishReferences: rankedReferences(current.map(unit => unit.name), state.player.items ?? []) } }
}

function reasonFor(candidate: Candidate) {
  const evidence = candidate.evidence
  const combat = evidence?.combat as Comparison
  const matched = combat && combat.averageSwingGain > 0 && combat.improved >= Math.ceil(combat.trials / 2)
    ? `This improved ${combat.improved} of ${combat.trials} matched fights, with a mean HP swing of +${combat.averageSwingGain}.`
    : undefined
  if (candidate.kind === "hold") return evidence?.target ? "Your available gold and estimated income can pay for the next slot and a unit that completes a trait tier."
    : "The visible shop and bench offer no stronger immediate use for this gold."
  if (candidate.kind === "buy" && evidence?.upgrade) return "This copy completes an evolution on your board."
  if (candidate.kind === "level" || candidate.kind === "deploy") {
    const traits = evidence?.activatedTraits as string[] | undefined
    if (matched) return matched
    if (traits?.length) return `This fields another unit and activates ${traits.map(nameOf).join(" and ")}.`
    return "You can fill the slot immediately with a unit you already own."
  }
  if (candidate.kind === "roll") {
    const odds = evidence?.odds as ReturnType<typeof rollEvidence>
    if (odds) return `The target appeared in ${odds.oneShopHits} of ${odds.samples} sampled shops. The budget leaves gold to buy the copy.`
    if (evidence?.freeRolls) return "This refresh preserves your gold."
    return "Your health is low, and the current shop and bench lack an affordable way to improve the board immediately."
  }
  if (candidate.kind === "draft" && evidence?.improvesRoles) return "This pick improves the strongest legal lineup after accounting for tanks, carries, support, and active traits."
  if (candidate.kind === "draft") return "This is the highest-scoring legal pick using your current units, trait breakpoints, and the offered cost."
  if (matched) return matched
  if (candidate.kind === "equip") return "This is a legal item assignment on a fielded unit."
  return undefined
}

export function engineAdvice(room: TrainingRoom) {
  const random = Math.random
  Math.random = seededRandom(7919 * room.state.stageLevel + 17)
  let decision: ReturnType<typeof coachDecision>
  try {
    decision = coachDecision(room)
  } finally {
    Math.random = random
  }
  if ("move" in decision) return decision
  const ranked = [...decision.candidates].sort((a, b) => b.fallback - a.fallback)
  const selected = ranked[0]
  const alternative = ranked.find(candidate => candidate.kind !== selected.kind && candidate.fallback >= selected.fallback - 4)
  return { move: selected.move, reason: reasonFor(selected), alternative: alternative?.move }
}

export async function coachMove(room: TrainingRoom, judge?: typeof askCodex) {
  if (!judge) return engineAdvice(room).move
  const decision = coachDecision(room)
  if ("move" in decision) return decision.move
  const { candidates, state } = decision
  if (candidates.length === 1) return candidates[0].move
  const fallback = [...candidates].sort((a, b) => b.fallback - a.fallback)[0]
  try {
    const answer = await judge("coach", { ...state, candidates: candidates.map(({ fallback, ...candidate }, choice) => ({ choice, ...candidate })) })
    if (Number.isInteger(answer.choice) && candidates[answer.choice]) return candidates[answer.choice].move
  } catch {
    // Optional retrospective benchmark selectors can fail independently of the engine.
  }
  return fallback.move
}
