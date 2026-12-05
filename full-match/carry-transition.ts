import { SetSchema } from "../.full-upstream/node_modules/@colyseus/schema"
import { SynergyTiersThresholds } from "../.full-upstream/app/config"
import { OnChangePositionEffect, OnItemDroppedEffect, OnItemUnequippedEffect, OnSpotlightChangeEffect } from "../.full-upstream/app/core/effects/effect"
import { ItemEffects } from "../.full-upstream/app/core/effects/items"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { canSell } from "../.full-upstream/app/core/pokemon-entity"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { computeSynergies } from "../.full-upstream/app/models/colyseus-models/synergies"
import { PVEStages } from "../.full-upstream/app/models/pve-stages"
import { OnSellPokemonCommand } from "../.full-upstream/app/rooms/commands/game-commands"
import type { IPokemon } from "../.full-upstream/app/types"
import { EvolutionType } from "../.full-upstream/app/types/EvolutionRules"
import { Ability } from "../.full-upstream/app/types/enum/Ability"
import { GamePhaseState, Rarity } from "../.full-upstream/app/types/enum/Game"
import { Item, ItemComponents, RemovableItems, SynergyGivenByItem, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { fight } from "../engine"
import { captureSide } from "../replays"
import type { Scenario, Side } from "../types"
import { roleProfile } from "./draft-fit"
import type { OpponentForecast } from "./matchup-forecast"
import type { TrainingRoom } from "./room"

type Transition = { outgoing: Pokemon; incoming: Pokemon; items: Item[]; board: Side; value: number }
const equipmentTraits = [Synergy.NORMAL, Synergy.ARTIFICIAL, Synergy.HUMAN,
  Synergy.LIGHT, Synergy.FAIRY, Synergy.BUG, Synergy.GOURMET, Synergy.WATER, Synergy.ROCK]

const bypassesSwap = new Set([Pkm.DITTO, Pkm.MELTAN, Pkm.MANTYKE, Pkm.REMORAID])
const ordinaryMove = (unit: Pokemon) => !bypassesSwap.has(unit.name) &&
  unit.evolutionRule.type !== EvolutionType.PLACEMENT &&
  !PassiveEffects[unit.passive]?.some(effect => effect instanceof OnChangePositionEffect || effect instanceof OnSpotlightChangeEffect)
const transferrable = (item: Item) => !ItemComponents.includes(item) &&
  !(RemovableItems as readonly Item[]).includes(item) && !(UnholdableItems as readonly Item[]).includes(item) &&
  !Object.hasOwn(SynergyGivenByItem, item) && item !== Item.SHINY_CHARM && item !== Item.RARE_CANDY &&
  !ItemEffects[item]?.some(effect => effect instanceof OnItemDroppedEffect)
const tier = (trait: Synergy, count: number) => SynergyTiersThresholds[trait].filter(threshold => threshold <= count).length

function candidateTransitions(room: TrainingRoom, player: Player, side: Side): Transition[] {
  const roster = [...player.board.values()]
  const profiles = new Map(roster.map(unit => [unit.id, roleProfile(unit)]))
  const sellable = roster.filter(unit =>
    unit.positionY > 0 && unit.canBeBenched && unit.doesCountForTeamSize && ordinaryMove(unit) &&
    unit.items.size > 0 && [...unit.items].every(transferrable) &&
    (!unit.tm || unit.tm === Ability.DEFAULT) && unit.afterSell === Pokemon.prototype.afterSell &&
    ![...unit.items].some(item => ItemEffects[item]?.some(effect => effect instanceof OnItemUnequippedEffect)) &&
    unit.rarity !== Rarity.LEGENDARY && unit.rarity !== Rarity.UNIQUE &&
    canSell(unit.name, room.state.specialGameRule))
  const replacements = roster.filter(unit =>
    unit.positionY === 0 && unit.canBePlaced && unit.canHoldItems && unit.doesCountForTeamSize && ordinaryMove(unit) &&
    unit.evolutionRule.type !== EvolutionType.ITEM &&
    !PassiveEffects[unit.passive]?.some(effect => effect instanceof OnItemDroppedEffect))
  const results: Transition[] = []
  for (const outgoing of sellable) for (const incoming of replacements) {
    const items = [...outgoing.items]
    if ((outgoing.range === 1) !== (incoming.range === 1) ||
        incoming.items.size + items.length > 3 || items.some(item => incoming.items.has(item)) ||
        PkmFamily[outgoing.name] === PkmFamily[incoming.name]) continue
    const before = profiles.get(outgoing.id)!
    const after = profiles.get(incoming.id)!
    const value = after.base - before.base + items.length * 1.15
    // Test similar or better underlying units only. A bundle of held items must not
    // conceal a genuine upgrade, and an underpowered unit should not eat search budget.
    if (value < -2.5) continue
    const board = { ...side, units: side.units.filter(unit => unit.id !== outgoing.id).map(unit =>
      unit.id === incoming.id
        ? { ...unit, x: outgoing.positionX, y: outgoing.positionY, items: [...unit.items, ...items] }
        : unit) }
    const traits = computeSynergies(board.units.map(unit => {
      const live = player.board.get(unit.id)!
      return { name: live.name, index: live.index, passive: live.passive, positionY: unit.y,
        types: new SetSchema([...live.types]), items: new SetSchema(unit.items as Item[]) } as IPokemon
    }), player.bonusSynergies, player.specialGameRule)
    if (equipmentTraits.some(trait => tier(trait, traits.get(trait) ?? 0) !==
        tier(trait, player.synergies.get(trait) ?? 0))) continue
    const traitGain = [...traits].reduce((sum, [trait, count]) => sum +
      (tier(trait, count) - tier(trait, player.synergies.get(trait) ?? 0)) * (trait === Synergy.BABY ? 1 : 3), 0)
    results.push({ outgoing, incoming, items, board, value: value + traitGain })
  }
  return results.sort((a, b) => b.value - a.value).slice(0, 3)
}

/** Compare an itemized board with actual legal ways to recover and move the entire loadout. */
export function improveCarryTransition(room: TrainingRoom, player: Player, scouts: ReadonlyMap<string, Side>,
  forecast: readonly OpponentForecast[] = []): boolean {
  const { stageLevel: stage, phase } = room.state
  if (phase !== GamePhaseState.PICK || stage < 17 || stage in PVEStages || room.getTeamSize(player.board) < 5) return false
  const threats = forecast.flatMap(enemy => {
    const board = scouts.get(enemy.player.id)
    return board ? [{ ...enemy, board }] : []
  }).slice(0, 2)
  const coverage = threats.reduce((sum, enemy) => sum + enemy.probability, 0)
  if (coverage < 0.55) return false
  const side = captureSide(player)
  const candidates = candidateTransitions(room, player, side)
  if (!candidates.length) return false
  const scenario: Scenario = {
    id: "carry-transition", label: "", stage, hp: player.life, gold: player.money, shop: [],
    xp: 0, freeRolls: 0, additions: [], player: side, opponent: threats[0].board, original: "", weather: "",
    rule: room.state.specialGameRule ?? null, playerWasRed: false
  }
  const evaluate = (board: Side, confirmation: boolean) => threats.map(({ ghost, board: opponent }, index) => {
    const red = !ghost && (index % 2 === Number(confirmation))
    const seed = stage * 557 + player.life * 41 + index * 71 + Number(confirmation) * 139
    const outcome = fight(scenario, board, opponent, seed, red, "player", { ghost, life: player.life, tickMs: 16 })
    return {
      margin: ghost && outcome.outcome === "win" ? 0 : outcome.hpSwing,
      eliminated: outcome.outcome === "loss" && -outcome.hpSwing >= player.life
    }
  })
  const value = (baseline: ReturnType<typeof evaluate>, contender: ReturnType<typeof evaluate>) => {
    if (contender.some((score, i) => score.eliminated && !baseline[i].eliminated)) return -Infinity
    return contender.reduce((sum, score, i) =>
      sum + (score.margin - baseline[i].margin) * threats[i].probability, 0) / coverage
  }
  const base = evaluate(side, false)
  const ranked = candidates.map(candidate => ({ candidate, gain: value(base, evaluate(candidate.board, false)) }))
    .sort((a, b) => b.gain - a.gain)
  const best = ranked[0]
  if (best.gain < 5 || value(evaluate(side, true), evaluate(best.candidate.board, true)) < 3) return false
  const { outgoing, incoming, items } = best.candidate
  const client = room.fakeClient(player.id)
  const x = outgoing.positionX
  const y = outgoing.positionY
  room.move(client, incoming.id, x, y)
  if (player.getPokemonAt(x, y)?.id !== incoming.id || outgoing.positionY !== 0) return false
  room.dispatcher.dispatch(new OnSellPokemonCommand(), { client, pokemonId: outgoing.id })
  if (player.board.has(outgoing.id)) return false
  for (const item of items) room.equip(client, item, x, y)
  return items.every(item => incoming.items.has(item))
}
