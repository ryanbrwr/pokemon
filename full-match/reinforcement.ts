import { validUnitImitation, type UnitImitation } from "./unit-imitation"
import { inEarlyMarketScope, marketAggregate, marketHeads, marketKinds, marketWeightLimit, validMarketWeights, zeroMarket, type MarketWeights } from "./early-market"
import { ordinaryPositionChange, visitWidth } from "./move-visit-history"
import { economicKinds, inTownEconomyScope, townEconomyWidth, townEconomyWeightLimit } from "./stage20-town-economy"
import { readFileSync } from "node:fs"
import { SetSchema } from "../.full-upstream/node_modules/@colyseus/schema"
import { OnItemDroppedEffect, OnItemLostInCombatEffect } from "../.full-upstream/app/core/effects/effect"
import { ItemEffects } from "../.full-upstream/app/core/effects/items"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { computeSynergies } from "../.full-upstream/app/models/colyseus-models/synergies"
import { ExpTable, ItemStats, SynergyTiersThresholds } from "../.full-upstream/app/config"
import type { IPokemon } from "../.full-upstream/app/types"
import { Ability } from "../.full-upstream/app/types/enum/Ability"
import { EvolutionType } from "../.full-upstream/app/types/EvolutionRules"
import { ConsumableItems, Dishes, Item, ItemComponents, ItemRecipe, RemovableItems, Scarves, SynergyGivenByItem, SynergyStones, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Stat, GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { Pkm, PkmDuos, PkmFamily, type PkmDuo } from "../.full-upstream/app/types/enum/Pokemon"
import { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"
import { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import type { Action, TrainingRoom } from "./room"
import { frozenOptionLogits, optionReadoutHeads, optionReadoutLimit, optionReadoutSplits, optionResidualSplit,
  readFrozenOptionResidual, validOptionReadout, verifyFrozenOptionResidual, zeroOptionReadout,
  type FrozenOptionResidual, type OptionReadout } from "./option-residual"

const kinds = ["advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip", "combine", "town", "lock", "remove", "berry", "catch", "switch", "steer"] as const
type Kind = typeof kinds[number]
export enum MoveIntent { Reposition, BenchReorder, Field, Bench, Replace, Special }
const moveIntentCount = MoveIntent.Special + 1
export type Option = { kind: Kind; bias?: number; kindBias?: number; details?: readonly number[]; tokens?: readonly number[]; entities?: readonly number[]; moveIntent?: MoveIntent; lateBoardEffects?: readonly number[]; moveVisit?: readonly number[]; stage20TownEconomy?: readonly number[]; earlyMarket?: readonly number[]; imitationKind?: number; imitationTarget?: number }
export type Steering = [number, number]
export type Decision = { state: number[]; options: Option[]; chosen: number; actorWeight?: number; actorTarget?: number[]; strategy?: number; draft?: "keep" | "change"; steering?: Steering; logProbability?: number; value?: number; stage?: number; targetTemperature?: number; greedyTargetMix?: number; criticInput?: number[]; preparationState?: number }
export type Episode = { place: number; frozenOpponentScore?: number; craftOpponentScore?: number; decisions: Decision[]; actorStartStage?: number; rounds?: [stage: number, reward: number][] }
export type Learner = {
  version: 5; updates: number; encoder: number[][]; actor: number[][];
  critic: number[]; identity: number[][]; steering: number[][]; actionEffects?: true; preparationHistory?: true
  factorizedActions?: true
  kindOptions?: number[][]
  moveIntents?: number[][]
  lateBoardEffects?: number[][]
  fightActionPrior?: number[]
  preparationActionPrior?: { weights: number[][]; reference: number[][] }
  optionResidual?: FrozenOptionResidual
  optionReadout?: OptionReadout
  moveVisitReadout?: number[][]
  stage20TownEconomy?: number[][]
  townEconomyFromStage?: number
  townEconomyThroughStage?: number
  stage20PaidBias?: number
  earlyMarket?: MarketWeights
  unitImitation?: UnitImitation
}
const stateSize = 18
const previousDetailSize = 16
const detailSize = 24
const kindOptionSize = 1 + 2 * detailSize
const hiddenSize = 24
export const contextSize = stateSize + hiddenSize
const criticFeatures = 12
export const preparationHistorySize = 8
const width = contextSize + 2 * detailSize
const entitySize = 16
const entityWidth = width + 2 * entitySize
const identitySize = 512
const lateBoardKinds: readonly Kind[] = ["move", "switch", "equip", "combine"]
const moveVisitKinds: readonly Kind[] = ["move", "switch"]
const lateBoardSize = 6
export const clamp = (value: number, low = -1, high = 1) => Math.max(low, Math.min(high, value))

function network(randomize = false): Learner {
  return { version: 5, updates: 0,
    encoder: Array.from({ length: hiddenSize }, (_, row) =>
      Array.from({ length: stateSize }, (_, column) => randomize ? 0.15 * Math.sin((row + 1) * 13.31 + column * 43.57) : 0)),
    actor: kinds.map(() => Array<number>(width).fill(0)),
    critic: Array<number>(contextSize).fill(0),
    identity: kinds.map(() => Array<number>(identitySize).fill(0)),
    steering: Array.from({ length: 2 }, () => Array<number>(width).fill(0))
  }
}

export function blankLearner(): Learner { return network(true) }
function zeroMoveVisit() {
  return moveVisitKinds.map(() => Array<number>(visitWidth).fill(0))
}
export function expandMoveVisit(model: Learner): Learner {
  if (!model.factorizedActions) throw new Error("Move-visit readouts require factorized native actions")
  return model.moveVisitReadout ? model : { ...model, moveVisitReadout: zeroMoveVisit() }
}

const zeroTownEconomy = () => economicKinds.map(() => Array<number>(townEconomyWidth).fill(0))

export function expandEarlyMarket(model: Learner): Learner {
  if (!model.factorizedActions) throw new Error("Early market requires a factorized native policy.")
  return model.earlyMarket ? model : { ...model, earlyMarket: zeroMarket() }
}

export function expandStage20TownEconomy(model: Learner): Learner {
  if (!model.factorizedActions) throw new Error("Stage 20 town economy requires factorized native actions")
  return model.stage20TownEconomy ? model : { ...model, stage20TownEconomy: zeroTownEconomy() }
}

export function expandKindOptions(model: Learner): Learner {
  if (model.kindOptions) return model
  return { ...model, factorizedActions: true, kindOptions: kinds.map(() => Array<number>(kindOptionSize).fill(0)) }
}

export function usesMoveIntents(model: Learner) {
  return model.moveIntents !== undefined
}

export function expandMoveIntents(model: Learner): Learner {
  return usesMoveIntents(model) ? model
    : { ...model, moveIntents: Array.from({ length: moveIntentCount }, () => Array<number>(contextSize).fill(0)) }
}

export function usesLateBoardEffects(model: Learner) {
  return model.lateBoardEffects !== undefined
}

export function expandLateBoardEffects(model: Learner): Learner {
  return usesLateBoardEffects(model) ? model
    : { ...model, lateBoardEffects: lateBoardKinds.map(() => Array<number>(lateBoardSize * 2).fill(0)) }
}

export function expandCritic(model: Learner): Learner {
  return model.critic.length === contextSize
    ? { ...model, critic: model.critic.concat(Array<number>(criticFeatures).fill(0)) }
    : model
}

export function usesExpandedCritic(model: Learner) {
  return model.critic.length > contextSize
}

export function usesExpandedObservation(model: Learner) {
  return model.encoder[0].length > stateSize
}

export function expandPolicyObservation(model: Learner): Learner {
  if (usesExpandedObservation(model)) return model
  return { ...model, encoder: model.encoder.map(row => row.concat(Array<number>(criticFeatures).fill(0))) }
}

export function expandPreparationHistory(model: Learner): Learner {
  if (model.preparationHistory) return model
  const expanded = expandPolicyObservation(model)
  return { ...expanded, preparationHistory: true,
    encoder: expanded.encoder.map(row => row.concat(Array<number>(preparationHistorySize).fill(0))) }
}

export function usesEntityObservation(model: Learner) {
  return model.actor[0].length === entityWidth
}

export function expandEntityObservation(model: Learner): Learner {
  if (usesEntityObservation(model)) return model
  const extend = (rows: number[][]) => rows.map(row => row.concat(Array<number>(2 * entitySize).fill(0)))
  return { ...model, actor: extend(model.actor), steering: extend(model.steering) }
}

export function readLearner(path: string): Learner {
  const model: Omit<Learner, "version" | "steering"> & { version: number; steering?: number[][] } = JSON.parse(readFileSync(path, "utf8"))
  const finiteRow = (row: unknown, size: number) =>
    Array.isArray(row) && row.length === size && row.every(value => typeof value === "number" && Number.isFinite(value))
  const finiteMatrix = (matrix: unknown, rows: number, columns: number) =>
    Array.isArray(matrix) && matrix.length === rows && matrix.every(row => finiteRow(row, columns))
  const lacksSteering = model.version === 3
  const canMigrate = lacksSteering || model.version === 4
  const savedWidth = canMigrate ? contextSize + 2 * previousDetailSize :
    model.actor?.[0]?.length === entityWidth ? entityWidth : width
  const availableKinds = lacksSteering ? kinds.length - 2 : kinds.length
  const observationWidth = stateSize + criticFeatures + (model.preparationHistory ? preparationHistorySize : 0)
  if ((!canMigrate && model.version !== 5) || model.actionEffects !== undefined && model.actionEffects !== true ||
      model.preparationHistory !== undefined && (model.preparationHistory !== true || model.version !== 5) ||
      model.factorizedActions !== undefined && (model.factorizedActions !== true || model.version !== 5) ||
      model.kindOptions !== undefined && (!model.factorizedActions || !finiteMatrix(model.kindOptions, kinds.length, kindOptionSize)) ||
      model.moveIntents !== undefined && (model.version !== 5 || !finiteMatrix(model.moveIntents, moveIntentCount, contextSize)) ||
      model.lateBoardEffects !== undefined && (model.version !== 5 || !finiteMatrix(model.lateBoardEffects, lateBoardKinds.length, lateBoardSize * 2)) ||
      model.fightActionPrior !== undefined && (!model.factorizedActions || !finiteRow(model.fightActionPrior, kinds.length)) ||
      model.preparationActionPrior !== undefined && (!model.preparationHistory || !model.factorizedActions ||
        !model.preparationActionPrior ||
        !finiteMatrix(model.preparationActionPrior.weights, kinds.length, observationWidth) ||
        !finiteMatrix(model.preparationActionPrior.reference, kinds.length, contextSize)) ||
      !Number.isSafeInteger(model.updates) || model.updates < 0 ||
      !finiteMatrix(model.actor, availableKinds, savedWidth) ||
      !(!model.preparationHistory && finiteMatrix(model.encoder, hiddenSize, stateSize) ||
        model.version === 5 && finiteMatrix(model.encoder, hiddenSize, observationWidth)) ||
      !finiteMatrix(model.identity, availableKinds, identitySize) ||
      !(finiteRow(model.critic, contextSize) || model.version === 5 && finiteRow(model.critic, contextSize + criticFeatures)) ||
      (!lacksSteering && !finiteMatrix(model.steering, 2, savedWidth))) {
    throw new Error("Invalid neural RL checkpoint")
  }
  if (model.moveVisitReadout !== undefined && (!model.factorizedActions || !finiteMatrix(model.moveVisitReadout, moveVisitKinds.length, visitWidth))) {
    throw new Error("Invalid move-visit readout shape")
  }
  if (model.earlyMarket !== undefined && (!model.factorizedActions || !validMarketWeights(model.earlyMarket))) {
    throw new Error("Invalid early market checkpoint.")
  }
  if (model.stage20TownEconomy !== undefined && (!model.factorizedActions ||
      !finiteMatrix(model.stage20TownEconomy, economicKinds.length, townEconomyWidth) ||
      model.stage20TownEconomy.some(row => row.some(weight => Math.abs(weight) > townEconomyWeightLimit)))) {
    throw new Error("Invalid stage 20 town economy head")
  }
  if (model.townEconomyFromStage !== undefined || model.townEconomyThroughStage !== undefined) {
    const { townEconomyFromStage: start = 20, townEconomyThroughStage: end = 20 } = model
    if (!model.stage20TownEconomy || !Number.isInteger(start) || !Number.isInteger(end) ||
        start < 1 || end > 60 || start > end) {
      throw new Error("Invalid town economy stage range")
    }
  }
  if (model.stage20PaidBias !== undefined && (!model.factorizedActions ||
      !Number.isFinite(model.stage20PaidBias) || Math.abs(model.stage20PaidBias) > 3)) {
    throw new Error("Invalid stage 20 paid-action bias")
  }
  if (model.optionResidual !== undefined) {
    if (model.version !== 5 || !model.factorizedActions || !model.actionEffects || !model.preparationHistory) {
      throw new Error("Frozen option residuals require the current factorized action and preparation features.")
    }
    verifyFrozenOptionResidual(model.optionResidual)
  }
  if (model.optionReadout !== undefined && (!model.optionResidual || !validOptionReadout(model.optionReadout))) {
    throw new Error("Invalid option readout. It requires a frozen option residual and bounded weights.")
  }
  if (model.unitImitation !== undefined && (!model.factorizedActions || !validUnitImitation(model.unitImitation))) {
    throw new Error("Unit imitation requires a valid factorized action checkpoint.")
  }
  if (!canMigrate) return { ...model, version: 5, steering: model.steering! }
  const defaults = network()
  const expand = (row: number[]) => [
    ...row.slice(0, contextSize + previousDetailSize),
    ...Array<number>(detailSize - previousDetailSize).fill(0),
    ...row.slice(contextSize + previousDetailSize),
    ...Array<number>(detailSize - previousDetailSize).fill(0),
  ]
  return { ...model, version: 5,
    actor: model.actor.map(expand).concat(defaults.actor.slice(availableKinds)),
    identity: model.identity.concat(defaults.identity.slice(availableKinds)),
    steering: lacksSteering ? defaults.steering : model.steering!.map(expand)
  }
}

export function packageOptionResidual(basePath: string, earlyPath: string, latePath: string): Learner {
  const optionResidual = readFrozenOptionResidual(basePath, earlyPath, latePath)
  return { ...readLearner(basePath), optionResidual }
}

export function withoutOptionResidual(model: Learner): Learner {
  if (!model.optionResidual) return model
  const { optionResidual: _frozen, optionReadout: _readout, ...native } = model
  return native
}

export function expandOptionReadout(model: Learner): Learner {
  if (!model.optionResidual) throw new Error("A trainable option readout requires a frozen option residual.")
  return model.optionReadout ? model : { ...model, optionReadout: zeroOptionReadout() }
}

export type PrepActor = (state: number[], options: Option[], record?: boolean) => { index: number; steering?: Steering }
export function observation(room: TrainingRoom, player: Player) {
  const units = [...player.board.values()]
  const field = units.filter(unit => unit.positionY > 0 && unit.doesCountForTeamSize)
  const bench = units.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)
  const level = player.experienceManager.level
  const xp = player.experienceManager.experience
  const hp = [...room.state.players.values()].filter(other => other.alive).map(other => other.life)
  const traits = [...player.synergies].reduce((sum, [trait, count]) =>
    sum + (SynergyTiersThresholds[trait] ?? []).filter(step => step <= count).length, 0)
  return [1, clamp(room.state.stageLevel / 35), player.life / 100, clamp(player.money / 70),
    level / 9, clamp(((ExpTable[level] ?? xp) - xp) / 72), field.length / 9, bench.length / 8,
    clamp(field.reduce((sum, unit) => sum + unit.stars, 0) / 24),
    clamp(field.reduce((sum, unit) => sum + unit.items.size, 0) / 18),
    clamp(traits / 12), clamp(player.streak / 8), clamp(player.shopFreeRolls / 6),
    hp.length / 8, clamp((player.life - hp.reduce((sum, life) => sum + life, 0) / hp.length) / 65),
    clamp(player.items.filter(item => !ItemComponents.includes(item)).length / 5),
    room.state.phase === GamePhaseState.TOWN ? 1 : room.state.phase === GamePhaseState.FIGHT ? -1 : 0, Number(player.shopLocked)]
}

export function boardObservation(room: TrainingRoom, player: Player) {
  const units = [...player.board.values()]
  const field = units.filter(unit => unit.positionY > 0 && unit.doesCountForTeamSize)
  const bench = units.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)
  const ownStars = field.reduce((sum, unit) => sum + unit.stars, 0)
  const rivals = [...room.state.players.values()].filter(other => other.id !== player.id && other.alive)
  let rivalLevel = 0, rivalStars = 0
  for (const other of rivals) {
    rivalLevel += other.experienceManager.level
    for (const unit of other.board.values()) {
      if (unit.positionY > 0 && unit.doesCountForTeamSize) rivalStars += unit.stars
    }
  }
  const copies = new Map<Pkm, number>()
  for (const unit of units) copies.set(unit.name, (copies.get(unit.name) ?? 0) + 1)
  const shop = player.shop.filter(name => name !== Pkm.DEFAULT && getBuyPrice(name, room.state.specialGameRule) <= player.money)
  const capacity = getMaxTeamSize(player.experienceManager.level, room.state.specialGameRule)
  return [
    clamp((capacity - field.length) / 9),
    clamp(bench.reduce((sum, unit) => sum + unit.stars, 0) / 16),
    clamp(Math.max(0, ...bench.map(unit => unit.stars)) / 3),
    clamp(field.reduce((sum, unit) => sum + unit.maxHP, 0) / 1800),
    clamp(Math.max(0, ...field.map(unit => unit.atk)) / 40),
    clamp(field.reduce((sum, unit) => sum + Number(unit.range <= 1), 0) / 9),
    clamp(shop.length / 8),
    clamp(shop.filter(name => (copies.get(name) ?? 0) >= 2).length / 4),
    clamp([...copies.values()].filter(n => n >= 2).length / 5),
    clamp(player.items.filter(item => ItemComponents.includes(item)).length / 8),
    rivals.length ? clamp((player.experienceManager.level - rivalLevel / rivals.length) / 9) : 0,
    rivals.length ? clamp((ownStars - rivalStars / rivals.length) / 24) : 0,
  ]
}


export function publicLobbyObservation(room: TrainingRoom, player: Player) {
  function visibleBoard(owner: Player) {
    const field = [...owner.board.values()].filter(unit => unit.positionY > 0 && unit.doesCountForTeamSize)
    const traits = [...owner.synergies].reduce((total, [trait, count]) =>
      total + (SynergyTiersThresholds[trait] ?? []).filter(step => step <= count).length, 0)
    return [
      owner.life / 100, clamp(owner.streak / 8), clamp(owner.experienceManager.level / 9),
      clamp(field.length / 9), clamp(traits / 12),
      clamp(field.reduce((sum, unit) => sum + unit.stars, 0) / 24),
      clamp(field.reduce((sum, unit) => sum + unit.maxHP, 0) / 1800),
      clamp(field.reduce((sum, unit) => sum + unit.atk, 0) / 220),
      clamp(field.reduce((sum, unit) => sum + unit.def + unit.speDef, 0) / 280),
      clamp(field.reduce((sum, unit) => sum + [...unit.items].filter(item => !ItemComponents.includes(item)).length, 0) / 20),
    ]
  }
  const own = visibleBoard(player)
  const rivals = [...room.state.players.values()].filter(other => other.alive && other.id !== player.id).map(visibleBoard)
  return own.flatMap((value, index) => {
    if (!rivals.length) return [0, 0, 0]
    const values = rivals.map(board => board[index])
    const average = values.reduce((sum, stat) => sum + stat, 0) / values.length
    return [average, value - Math.max(...values), Math.sqrt(
      values.reduce((sum, stat) => sum + (stat - average) ** 2, 0) / values.length)]
  })
}

function identityToken(value: string) {
  let hash = 2166136261
  for (let i = 0; i < value.length; i++) hash = Math.imul(hash ^ value.charCodeAt(i), 16777619)
  return (hash >>> 0) % identitySize
}

const equipmentSynergies = [Synergy.NORMAL, Synergy.ARTIFICIAL, Synergy.GOURMET, Synergy.BUG, Synergy.LIGHT]
const completedItems = (items: Iterable<Item>) => [...items].filter(item => !ItemComponents.includes(item)).length
const isSynergyStone = (item: Item) => (SynergyStones as readonly Item[]).includes(item)
const ordinaryGear = (item: Item) => !ConsumableItems.includes(item) &&
  !(Dishes as readonly Item[]).includes(item) && !(Scarves as readonly Item[]).includes(item) &&
  !(UnholdableItems as readonly Item[]).includes(item)

function craftedItem(a: Item, b: Item) {
  return (Object.keys(ItemRecipe) as Item[]).find(item => {
    const parts = ItemRecipe[item]
    return parts && (parts[0] === a && parts[1] === b || parts[0] === b && parts[1] === a)
  })
}

function lateBoardPreview(player: Player, units: Pokemon[], bySquare: Map<number, Pokemon>) {
  const cache = new Map<string, readonly number[] | undefined>()
  const depth = (trait: Synergy, count: number) => SynergyTiersThresholds[trait].filter(tier => tier <= count).length
  const beforeDepths = new Map([...player.synergies].map(([trait, count]) => [trait, depth(trait, count)]))
  const compute = (fieldDelta: number, crafted: number, change: (unit: Pokemon, copy: IPokemon) => void) => {
    // Native synergy calculation mutates types and form index. These copies have no live references.
    const board = units.map(unit => {
      const copy = { name: unit.name, index: unit.index, passive: unit.passive, positionY: unit.positionY,
        types: new SetSchema([...unit.types]), items: new SetSchema([...unit.items]) } as IPokemon
      change(unit, copy)
      return copy
    })
    const after = computeSynergies(board, player.bonusSynergies, player.specialGameRule)
    const afterDepths = new Map([...after].map(([trait, count]) => [trait, depth(trait, count)]))
    // These thresholds can trigger additional native changes to the held items or the board.
    if (equipmentSynergies.some(trait => (beforeDepths.get(trait) ?? 0) !== (afterDepths.get(trait) ?? 0))) return
    let gains = 0, losses = 0, deeperGains = 0, deeperLosses = 0
    for (const [trait, next] of afterDepths) {
      const before = beforeDepths.get(trait) ?? 0
      gains += Math.max(0, next - before)
      losses += Math.max(0, before - next)
      deeperGains += Math.max(0, next - Math.max(1, before))
      deeperLosses += Math.max(0, before - Math.max(1, next))
    }
    return [gains / 4, losses / 4, deeperGains / 4, deeperLosses / 4, fieldDelta / 3, crafted]
  }
  const get = (key: string, preview: () => readonly number[] | undefined) => {
    if (!cache.has(key)) cache.set(key, preview())
    return cache.get(key)
  }
  return (action: Action) => {
    const item = action.item
    if (action.type === "combine" && item && action.other) {
      const other = action.other
      if (!ItemComponents.includes(item) || !ItemComponents.includes(other) || item === Item.SILK_SCARF || other === Item.SILK_SCARF) return
      const result = craftedItem(item, other)
      if (result && ordinaryGear(result) && !ItemComponents.includes(result)) return [0, 0, 0, 0, 0, 1]
      return
    }
    const target = bySquare.get((action.x ?? -1) + 8 * (action.y ?? -1))
    if (action.type === "equip" && !action.zone && item && target && target.positionY > 0) {
      if (!ordinaryGear(item) || target.evolutionRule.type === EvolutionType.ITEM || !target.canHoldItems ||
          !isSynergyStone(item) && ItemEffects[item]?.some(effect => effect instanceof OnItemDroppedEffect) ||
          PassiveEffects[target.passive]?.some(effect => effect instanceof OnItemDroppedEffect)) return
      return get("equip/" + target.id + "/" + item, () => {
        const held = new Set([...target.items])
        const component = ItemComponents.includes(item) ? [...held].find(heldItem => ItemComponents.includes(heldItem)) : undefined
        const result = component ? craftedItem(item, component) : item
        if (!result || !ordinaryGear(result) || component === Item.SILK_SCARF) return
        const alreadyHeld = held.has(result) || (isSynergyStone(result) || !!component && result === Item.FRIEND_BOW) &&
          target.types.has(SynergyGivenByItem[result])
        if (!component && (alreadyHeld || held.size >= 3)) return
        if (component) held.delete(component)
        if (!alreadyHeld) held.add(result)
        return compute(completedItems(held) - completedItems(target.items), Number(!!component && !ItemComponents.includes(result)), (unit, copy) => {
          if (unit === target) copy.items = new SetSchema([...held])
        })
      })
    }
    if (action.type !== "move" && action.type !== "switch") return
    const source = player.board.get(action.id!)
    const toField = action.y! > 0
    if (!source || (source.positionY > 0) === toField ||
        !ordinaryPositionChange(source) || target && !ordinaryPositionChange(target)) return
    const incoming = toField ? source : target
    const outgoing = toField ? target : source
    if (outgoing && (outgoing.tm && outgoing.tm !== Ability.DEFAULT || [...outgoing.items].some(item =>
      ItemEffects[item]?.some(effect => effect instanceof OnItemLostInCombatEffect) ||
      player.specialGameRule === SpecialGameRule.SLAMINGO || RemovableItems.includes(item) && SynergyGivenByItem[item]))) return
    return get("roster/" + (incoming?.id ?? "") + "/" + (outgoing?.id ?? ""), () =>
      compute((incoming ? completedItems(incoming.items) : 0) - (outgoing ? completedItems(outgoing.items) : 0), 0, (unit, copy) => {
        if (unit === incoming) copy.positionY = 1
        if (unit === outgoing) copy.positionY = 0
      }))
  }
}

export function actionFeatures(room: TrainingRoom, player: Player, actions: Action[], includeEntities = false,
  includeActionEffects = false, includeMoveIntents = false, includeLateBoardEffects = false): Option[] {
  const units = [...player.board.values()]
  const field = units.filter(unit => unit.positionY > 0)
  const bySquare = new Map(units.map(unit => [unit.positionX + 8 * unit.positionY, unit]))
  const preview = includeLateBoardEffects && room.state.stageLevel >= 21 && room.state.phase === GamePhaseState.PICK
    ? lateBoardPreview(player, units, bySquare) : undefined
  const capacity = getMaxTeamSize(player.experienceManager.level, room.state.specialGameRule)
  const fielded = room.getTeamSize(player.board)
  const roomOnBoard = fielded < capacity
  const fieldableBench = includeActionEffects
    ? units.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize).length
    : 0
  const counts = new Map<Pkm, number>()
  if (includeEntities) for (const unit of units) counts.set(unit.name, (counts.get(unit.name) ?? 0) + 1)
  const matchup = (added: readonly Synergy[], removed: readonly Synergy[] = []) => {
    let gain = 0, loss = 0, total = 0, near = 0
    for (const trait of new Set([...added, ...removed])) {
      const previous = player.synergies.get(trait) ?? 0
      const next = previous + Number(added.includes(trait)) - Number(removed.includes(trait))
      const tiers = SynergyTiersThresholds[trait] ?? []
      gain += tiers.filter(tier => previous < tier && tier <= next).length
      loss += tiers.filter(tier => next < tier && tier <= previous).length
      total += previous
      near += Number(tiers.includes(next + 1))
    }
    return [gain / 3, loss / 3, total / 16, near / 3]
  }
  const pokemonEntity = (name: Pkm, removed?: readonly Synergy[], actualTypes?: readonly Synergy[]) => {
    const unit = getPokemonData(name)
    return [unit.hp / 260, unit.pp / 160, unit.stars / 3, unit.range / 6,
      (counts.get(name) ?? 0) / 3, ...matchup(actualTypes ?? unit.types, removed)]
  }
  const featureForItem = (item: keyof typeof ItemStats) => {
    const stats = ItemStats[item] ?? {}
    return [(stats[Stat.HP] ?? 0) / 160, (stats[Stat.DEF] ?? 0) / 20, (stats[Stat.ATK] ?? 0) / 20,
      (stats[Stat.AP] ?? 0) / 100, (stats[Stat.PP] ?? 0) / 40]
  }
  const buyFeatures = (name: Pkm, price: number) => {
    const unit = getPokemonData(name)
    const shares = field.reduce((sum, unit) => sum + Number(PkmFamily[unit.name] === PkmFamily[name]), 0)
    const traits = unit.types.filter(trait =>
      (SynergyTiersThresholds[trait] ?? []).includes((player.synergies.get(trait) ?? 0) + 1)).length
    return [price / 8, unit.hp / 220, unit.pp / 150, unit.range / 5, unit.stars / 3, shares / 3,
      units.filter(other => other.name === name).length / 3, traits / 3, Number(roomOnBoard)]
  }
  return actions.map(action => {
    const kind = action.type as Kind
    let details: number[] = []
    let moveIntent: MoveIntent | undefined
    let extended: number[] = []
    let entities: number[] | undefined
    const ids: string[] = []
    if (action.item) ids.push("item/" + action.item)
    if (action.other) ids.push("other/" + action.other)
    if (kind === "buy" || kind === "remove") {
      const name = player.shop[action.index!]
      details = buyFeatures(name, getBuyPrice(name, room.state.specialGameRule))
      if (includeEntities) entities = [...pokemonEntity(name),
        player.shop.filter(offer => offer === name).length / 3,
        (player.money - getBuyPrice(name, room.state.specialGameRule)) / 50]
      ids.push("pokemon/" + name)
    } else if (kind === "choice") {
      const choice = player.choices.find(other => other.id === action.id)!
      const name = choice.pokemons[action.index!]
      const pokemon = name ? (PkmDuos[name as PkmDuo]?.[0] ?? name as Pkm) : undefined
      const item = choice.items[action.index!]
      details = pokemon ? buyFeatures(pokemon, choice.costs[action.index!] ?? 0) : []
      if (pokemon) ids.push("pokemon/" + pokemon, "choice/" + choice.type)
      if (item) { details.push(...featureForItem(item)); ids.push("item/" + item) }
      if (includeEntities) entities = pokemon ? pokemonEntity(pokemon) : item ? featureForItem(item) : undefined
      const second = name ? PkmDuos[name as PkmDuo]?.[1] : undefined
      if (second) extended = buyFeatures(second, 0).slice(1)
    } else if (kind === "move" || kind === "switch" || kind === "sell" || kind === "equip") {
      const target = bySquare.get((action.x ?? -1) + 8 * (action.y ?? -1))
      const unit = kind === "equip" ? target : player.board.get(action.id!)
      if (unit) details = [unit.maxHP / 300, unit.atk / 35, unit.stars / 3, unit.range / 5, unit.items.size / 3,
        Number(unit.positionY > 0), (action.y ?? 0) / 3, Math.abs((action.x ?? 3.5) - 3.5) / 3.5,
        Number(roomOnBoard), Number(!!target), target ? target.stars / 3 : 0,
        (action.x ?? unit.positionX) / 7, unit.positionX / 7, unit.positionY / 3]
      if (unit) ids.push("pokemon/" + unit.name)
      if ((kind === "move" || kind === "switch") && target) ids.push("target/" + target.name)
      if (includeMoveIntents && unit && (kind === "move" || kind === "switch")) {
        const sourceOnBoard = unit.positionY > 0
        const destinationOnBoard = action.y! > 0
        const special = kind === "move" && (unit.name === Pkm.DITTO && !sourceOnBoard && target?.canBeCloned ||
          unit.name === Pkm.MELTAN && target?.name === Pkm.MELMETAL)
        if (special) moveIntent = MoveIntent.Special
        else if (sourceOnBoard === destinationOnBoard) moveIntent = sourceOnBoard ? MoveIntent.Reposition : MoveIntent.BenchReorder
        else if (target) moveIntent = MoveIntent.Replace
        else moveIntent = destinationOnBoard ? MoveIntent.Field : MoveIntent.Bench
      }
      if (includeActionEffects && unit && (kind === "move" || kind === "switch")) {
        const sourceOnBoard = unit.positionY > 0
        const destinationOnBoard = action.y! > 0
        const crossBoundary = sourceOnBoard !== destinationOnBoard
        const special = unit.name === Pkm.DITTO && target?.canBeCloned ||
          unit.name === Pkm.MELTAN && target?.name === Pkm.MELMETAL
        if (!special) {
          const added = crossBoundary ? destinationOnBoard ? unit : target : undefined
          const removed = crossBoundary ? sourceOnBoard ? unit : target : undefined
          const [tiersGained, tiersLost] = matchup(
            added ? [...added.types] : [], removed ? [...removed.types] : [])
          details.push(
            Number(added?.doesCountForTeamSize ?? false) - Number(removed?.doesCountForTeamSize ?? false),
            Number(sourceOnBoard && destinationOnBoard),
            Number(!sourceOnBoard && destinationOnBoard), Number(sourceOnBoard && !destinationOnBoard),
            Number(crossBoundary && !!target), Number(!sourceOnBoard && !destinationOnBoard),
            tiersGained, tiersLost,
            ((added?.maxHP ?? 0) - (removed?.maxHP ?? 0)) / 300,
            ((added?.stars ?? 0) - (removed?.stars ?? 0)) / 3,
          )
        }
      }
      if (action.zone) ids.push("zone/" + action.zone)
      if (action.item) details.push(...featureForItem(action.item))
      if (kind === "equip" && unit) {
        details.push(unit.ap / 100, unit.def / 20, unit.speDef / 20, unit.maxPP / 150)
      }
      if (includeEntities && unit) {
        if (kind === "equip" && action.item) {
          const trait = SynergyGivenByItem[action.item]
          entities = [...featureForItem(action.item), unit.atk / 35, unit.range / 6, unit.maxHP / 300,
            unit.ap / 100, unit.maxPP / 150, unit.items.size / 3, Number(unit.positionY > 0),
            ...(trait ? matchup([trait]) : [])]
        } else {
          const incoming = unit.positionY === 0 && (action.y ?? 0) > 0
          const outgoing = unit.positionY > 0 && action.y === 0
          const added = incoming ? unit : outgoing ? target : undefined
          const removed = incoming ? target : outgoing ? unit : undefined
          entities = [...pokemonEntity(unit.name, removed ? [...removed.types] : [],
            added ? [...added.types] : []),
            Number(incoming), Number(outgoing), Number(!!target),
            (unit.maxHP - (target?.maxHP ?? 0)) / 300, (unit.atk - (target?.atk ?? 0)) / 35,
            (unit.stars - (target?.stars ?? 0)) / 3, (unit.items.size - (target?.items.size ?? 0)) / 3]
        }
      }
    } else if (kind === "advance" && includeActionEffects) {
      details = [Math.max(0, capacity - fielded) / 9, fieldableBench / 8,
        Math.min(Math.max(0, capacity - fielded), fieldableBench) / 8,
        player.items.length / 12, player.choices.length / 4]
    } else if (kind === "xp") {
      const level = player.experienceManager.level
      const bench = units.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)
      extended = [
        Math.max(0, ...bench.map(unit => unit.stars)) / 3,
        Number(roomOnBoard), player.experienceManager.expNeeded / 72,
        getMaxTeamSize(level + 1, room.state.specialGameRule) / 9,
      ]
    } else if (kind === "reroll" || kind === "lock") {
      if (includeActionEffects && kind === "lock") {
        details = [Number(!player.shopLocked), Number(player.shopLocked)]
      }
      const offers = player.shop.filter(name => name !== Pkm.DEFAULT)
      const families = new Set(field.map(unit => PkmFamily[unit.name]))
      extended = [
        offers.length / 8,
        offers.filter(name => families.has(PkmFamily[name])).length / 8,
        offers.filter(name => units.some(unit => unit.name === name)).length / 8,
        Math.max(0, ...offers.map(name => getBuyPrice(name, room.state.specialGameRule))) / 8,
      ]
      if (includeEntities) {
        const shop = [...player.shop].slice(0, 8)
        entities = [
          ...shop.map(name => (counts.get(name) ?? 0) / 3),
          ...Array<number>(Math.max(0, 8 - shop.length)).fill(0),
          ...shop.map(name => name === Pkm.DEFAULT ? 0 : getBuyPrice(name, room.state.specialGameRule) / 8),
        ]
      }
    } else if (kind === "combine") {
      const result = Object.entries(ItemRecipe).find(([, parts]) => parts?.length === 2 &&
        (parts[0] === action.item && parts[1] === action.other || parts[1] === action.item && parts[0] === action.other))?.[0]
      if (result) details = [...featureForItem(result as keyof typeof ItemStats), Number(Object.hasOwn(SynergyGivenByItem, result))]
    } else if (kind === "steer") {
      const avatar = room.state.avatars.get(player.id)!
      const targets = [...room.state.portals.values(), ...room.state.floatingItems.values()]
        .filter(target => !target.avatarId)
        .sort((a, b) => Math.hypot(a.x - avatar.x, a.y - avatar.y) - Math.hypot(b.x - avatar.x, b.y - avatar.y))
      details = [avatar.x / 700, avatar.y / 500, Number(!!avatar.portalId || !!avatar.itemId),
        ...targets.slice(0, 4).flatMap(target => [(target.x - avatar.x) / 700, (target.y - avatar.y) / 500])]
    } else if (kind === "town") {
      const avatar = room.state.avatars.get(player.id)!
      const item = [...room.state.floatingItems.values()].find(target => target.x === action.x && target.y === action.y)
      details = [Math.hypot(avatar.x - action.x!, avatar.y - action.y!) / 12, Number(!!item)]
      if (item) { details.push(...featureForItem(item.name)); ids.push("item/" + item.name) }
      const portal = [...room.state.portals.values()].find(target => target.x === action.x && target.y === action.y)
      if (portal) {
        ids.push("portal/" + portal.map)
        for (const symbol of room.state.symbols.values()) if (symbol.portalId === portal.id) {
          ids.push("trait/" + symbol.synergy)
          details.push(clamp((player.synergies.get(symbol.synergy) ?? 0) / 8))
        }
      }
      details.push((action.x! - avatar.x) / 100, (action.y! - avatar.y) / 100)
    }
    if (extended.length) {
      details = details.concat(Array<number>(Math.max(0, previousDetailSize - details.length)).fill(0), extended)
    }
    const lateEffects = preview?.(action)
    return { kind, details, ...(ids.length ? { tokens: ids.map(identityToken) } : {}), ...(entities ? { entities } : {}),
      ...(moveIntent === undefined ? {} : { moveIntent }), ...(lateEffects ? { lateBoardEffects: lateEffects } : {}) }
  })
}

function dot(a: readonly number[], b: readonly number[]) {
  return a.reduce((total, value, index) => total + value * b[index], 0)
}

function encoderInput(model: Learner, state: number[], extra?: number[]) {
  if (!usesExpandedObservation(model)) return state
  const count = model.encoder[0].length - stateSize
  return state.concat(Array.from({ length: count }, (_, index) => extra?.[index] ?? 0))
}

function featuresForState(model: Learner, state: number[], extra?: number[]) {
  const input = encoderInput(model, state, extra)
  return state.concat(model.encoder.map(row => Math.tanh(dot(input, row))))
}

function featuresForValue(model: Learner, context: number[], extra?: number[]) {
  if (!usesExpandedCritic(model)) return context
  return context.concat(Array.from({ length: criticFeatures }, (_, index) => extra?.[index] ?? 0))
}

export function placementFeatures(model: Learner, state: number[], extra?: number[]) {
  return featuresForValue(model, featuresForState(model, state, extra), extra)
}

export function placementEstimate(model: Learner, state: number[], extra?: number[]) {
  return 4.5 - 3.5 * Math.tanh(dot(placementFeatures(model, state, extra), model.critic))
}

type ActionRow = { index: number; detail: number[]; interactions: number[]; tokens: readonly number[]; entities: number[]; entityInteractions: number[]
  logit: number; probability: number; kindFeatures?: number[]; originalProbability?: number; kindMass?: number; conditional?: number; samplingFraction?: number
  moveIntent?: MoveIntent; moveVisit?: { head: number; features: readonly number[] }; lateBoard?: { kind: number; effects: readonly number[] } }

type ResidualLogits = ReturnType<typeof frozenOptionLogits> & { referenceKinds: Map<Kind, number>; referenceRows: ActionRow[] }
type ReadoutCapture = { split?: typeof optionReadoutSplits[number]; features?: ResidualLogits["readoutFeatures"] }

function alternatives(model: Learner, context: number[], options: Option[], targetTemperature = 1, greedyTargetMix = 0,
  rawInput?: number[], residual?: ResidualLogits, captureKinds?: Map<Kind, number>): ActionRow[] {
  const counts = new Map<Kind, number>()
  const kindFeatures = model.kindOptions ? new Map<Kind, number[]>() : undefined
  let kindBiases: Map<Kind, number> | undefined
  for (const option of options) {
    counts.set(option.kind, (counts.get(option.kind) ?? 0) + 1)
    if (option.kindBias !== undefined) (kindBiases ??= new Map()).set(option.kind, option.kindBias)
  }
  const paidBias = model.stage20PaidBias
  if (paidBias && context[16] === 1 && Math.round(context[1] * 35) === 20) {
    for (const kind of economicKinds) {
      if (!options.some(option => option.kind === kind && option.stage20TownEconomy)) continue
      kindBiases ??= new Map()
      kindBiases.set(kind, (kindBiases.get(kind) ?? 0) + paidBias)
    }
  }
  if (kindFeatures) for (const option of options) {
    let features = kindFeatures.get(option.kind)
    if (!features) {
      features = [clamp(Math.log1p(counts.get(option.kind)!) / 6),
        ...Array<number>(detailSize).fill(-1), ...Array<number>(detailSize).fill(1)]
      kindFeatures.set(option.kind, features)
    }
    for (let index = 0; index < detailSize; index++) {
      const detail = clamp(option.details?.[index] ?? 0)
      features[index + 1] = Math.max(features[index + 1], detail)
      features[index + 1 + detailSize] = Math.min(features[index + 1 + detailSize], detail)
    }
  }
  // Every alternative of the same kind shares its state-dependent term.
  const kindLogits = new Map<Kind, number>()
  for (const [kind, count] of counts) {
    const index = kinds.indexOf(kind)
    if (index < 0) throw new Error("Invalid native action kind")
    const prior = context[16] === 0 ? model.preparationActionPrior : undefined
    const correction = prior && rawInput ? dot(rawInput, prior.weights[index]) - dot(context, prior.reference[index]) : 0
    const evidence = model.kindOptions ? dot(kindFeatures!.get(kind)!, model.kindOptions[index]) : 0
    const fightPrior = context[16] === -1 ? model.fightActionPrior?.[index] ?? 0 : 0
    const logit = dot(context, model.actor[index]) + correction + evidence + fightPrior -
      (model.factorizedActions ? 0 : Math.log(count))
    const bias = kindBiases?.get(kind)
    kindLogits.set(kind, bias === undefined ? logit : logit + bias)
  }
  const moveIntentLogits = model.moveIntents?.map(weights => dot(context, weights))
  const rows = options.map(option => {
    const index = kinds.indexOf(option.kind)
    const actor = model.actor[index]
    const detail: number[] = []
    const interactions: number[] = []
    const entities: number[] = []
    const entityInteractions: number[] = []
    let logit = kindLogits.get(option.kind)! + (option.bias ?? 0)
    for (let i = 0; i < detailSize; i++) {
      const value = clamp(option.details?.[i] ?? 0)
      const interaction = value * context[stateSize + i]
      detail.push(value)
      interactions.push(interaction)
      logit += value * actor[contextSize + i]
      logit += interaction * actor[contextSize + detailSize + i]
    }
    if (actor.length === entityWidth) for (let i = 0; i < entitySize; i++) {
      const value = clamp(option.entities?.[i] ?? 0)
      const interaction = value * context[stateSize + i]
      entities.push(value)
      entityInteractions.push(interaction)
      logit += value * actor[width + i]
      logit += interaction * actor[width + entitySize + i]
    }
    const tokens = option.tokens ?? []
    logit += tokens.reduce((sum, token) => sum + model.identity[index][token], 0) / Math.max(1, tokens.length)
    const moveIntent = moveIntentLogits && option.moveIntent
    if (moveIntent !== undefined) {
      const intentLogit = moveIntentLogits![moveIntent]
      if (intentLogit !== 0) logit += intentLogit
    }
    const lateEffects = model.lateBoardEffects && option.lateBoardEffects
    const lateKind = lateEffects ? lateBoardKinds.indexOf(option.kind) : -1
    if (lateEffects && lateKind >= 0) {
      const head = model.lateBoardEffects![lateKind]
      for (let i = 0; i < lateBoardSize; i++) {
        const contribution = lateEffects[i] * (head[i] + context[stateSize + i] * head[lateBoardSize + i])
        if (contribution !== 0) logit += contribution
      }
    }
    const visitHead = model.moveVisitReadout && option.moveVisit ? moveVisitKinds.indexOf(option.kind) : -1
    const moveVisit = context[16] === 0 && model.moveVisitReadout && option.moveVisit && visitHead >= 0
      ? { head: visitHead, features: option.moveVisit }
      : undefined
    if (moveVisit) {
      if (moveVisit.features.length !== visitWidth || !moveVisit.features.every(feature =>
        Number.isFinite(feature) && feature >= 0 && feature <= 1)) {
        throw new Error("Invalid move-visit features")
      }
      const contribution = model.moveVisitReadout![visitHead].reduce((sum, weight, i) =>
        sum + weight * moveVisit.features[i], 0)
      if (contribution !== 0) logit += contribution
    }
    if (!Number.isFinite(logit)) throw new Error("Invalid native action features")
    return { index, detail, interactions, entities, entityInteractions, tokens, logit,
      ...(kindFeatures ? { kindFeatures: kindFeatures.get(option.kind) } : {}),
      ...(moveIntent === undefined ? {} : { moveIntent }),
      ...(moveVisit ? { moveVisit } : {}),
      ...(lateEffects && lateKind >= 0 ? { lateBoard: { kind: lateKind, effects: lateEffects } } : {}) }
  })
  if (captureKinds) for (const [kind, logit] of kindLogits) captureKinds.set(kind, logit)
  if (residual) {
    // The learned head and its reference are frozen. The derivatives of these
    // corrected logits are exactly those of the live native actor.
    for (const [kind, logit] of kindLogits) {
      kindLogits.set(kind, logit - residual.referenceKinds.get(kind)! + residual.kinds[kinds.indexOf(kind)])
    }
    for (const [index, row] of rows.entries()) {
      row.logit = row.logit - residual.referenceRows[index].logit + residual.targets[index]
    }
  }
  if (model.stage20TownEconomy && context[16] === 1 &&
      inTownEconomyScope(Math.round(context[1] * 35), GamePhaseState.TOWN, model)) {
    for (const [index, kind] of economicKinds.entries()) {
      const features = options.find(option => option.kind === kind && option.stage20TownEconomy)?.stage20TownEconomy
      if (!features) continue
      const delta = dot(features, model.stage20TownEconomy[index])
      if (delta) kindLogits.set(kind, kindLogits.get(kind)! + delta)
    }
  }
  if (model.earlyMarket && context[16] === -1 &&
      inEarlyMarketScope(Math.round(context[1] * 35), GamePhaseState.FIGHT)) {
    for (const kind of marketKinds) {
      const features = marketAggregate(options, kind)
      if (!features) continue
      const correction = dot(features, model.earlyMarket[kind].kind)
      if (correction !== 0) kindLogits.set(kind, kindLogits.get(kind)! + correction)
    }
    for (const [index, option] of options.entries()) {
      if (!option.earlyMarket || (option.kind !== "buy" && option.kind !== "remove")) continue
      const correction = dot(option.earlyMarket, model.earlyMarket[option.kind].target)
      if (correction !== 0) rows[index].logit += correction
    }
  }
  if (model.unitImitation) {
    const adjusted = new Set<Kind>()
    for (const [index, option] of options.entries()) {
      if (!adjusted.has(option.kind)) {
        kindLogits.set(option.kind, kindLogits.get(option.kind)! + (option.imitationKind ?? 0))
        adjusted.add(option.kind)
      }
      rows[index].logit += option.imitationTarget ?? 0
    }
  }
  if (model.factorizedActions) {
    const kindPeak = Math.max(...kindLogits.values())
    const kindWeights = new Map([...kindLogits].map(([kind, logit]) => [kinds.indexOf(kind), Math.exp(logit - kindPeak)]))
    const kindTotal = [...kindWeights.values()].reduce((sum, weight) => sum + weight, 0)
    const groupPeaks = Array<number>(kinds.length).fill(-Infinity)
    const bestTargets = Array<number>(kinds.length).fill(-1)
    const groupTotals = Array<number>(kinds.length).fill(0)
    for (const [target, row] of rows.entries()) if (row.logit > groupPeaks[row.index]) {
      groupPeaks[row.index] = row.logit
      bestTargets[row.index] = target
    }
    const targetWeights = rows.map(row => {
      const weight = Math.exp((row.logit - groupPeaks[row.index]) / targetTemperature)
      groupTotals[row.index] += weight
      return weight
    })
    return rows.map((row, index) => {
      const kindMass = kindWeights.get(row.index)! / kindTotal
      const conditional = targetWeights[index] / groupTotals[row.index]
      const sampled = (1 - greedyTargetMix) * conditional
      const mixture = sampled + (index === bestTargets[row.index] ? greedyTargetMix : 0)
      return { ...row, probability: kindMass * mixture, kindMass, conditional,
        ...(greedyTargetMix ? { samplingFraction: mixture > 0 ? sampled / mixture : 0 } : {}) }
    })
  }
  const peak = Math.max(...rows.map(row => row.logit))
  const weights = rows.map(row => Math.exp(row.logit - peak))
  const total = weights.reduce((sum, weight) => sum + weight, 0)
  const distribution = rows.map((row, index) => ({ ...row, probability: weights[index] / total }))
  if (targetTemperature === 1 && !greedyTargetMix) return distribution

  const groups = new Map<number, { mass: number; peak: number; denominator: number; best: number }>()
  for (const [index, row] of distribution.entries()) {
    const group = groups.get(row.index) ?? { mass: 0, peak: -Infinity, denominator: 0, best: index }
    group.mass += row.probability
    if (row.logit > group.peak) {
      group.peak = row.logit
      group.best = index
    }
    groups.set(row.index, group)
  }
  const conditionalWeights = distribution.map(row => {
    const group = groups.get(row.index)!
    const weight = Math.exp((row.logit - group.peak) / targetTemperature)
    group.denominator += weight
    return weight
  })
  return distribution.map((row, index) => {
    const group = groups.get(row.index)!
    const conditional = conditionalWeights[index] / group.denominator
    const sampled = (1 - greedyTargetMix) * conditional
    const mixture = sampled + (index === group.best ? greedyTargetMix : 0)
    return { ...row, originalProbability: row.probability, probability: group.mass * mixture,
      kindMass: group.mass, conditional, ...(greedyTargetMix ? { samplingFraction: mixture > 0 ? sampled / mixture : 0 } : {}) }
  })
}

function scoreOptions(model: Learner, state: number[], context: number[], options: Option[], targetTemperature = 1,
  greedyTargetMix = 0, extra?: number[], stage?: number, input?: number[], readoutCapture?: ReadoutCapture,
  targetKind?: Kind) {
  const priorInput = model.preparationActionPrior ? input ?? encoderInput(model, state, extra) : undefined
  const pack = model.optionResidual
  if (!pack || options.length < 2) return alternatives(model, context, options, targetTemperature, greedyTargetMix, priorInput)
  // Existing diagnostics can recover nonsaturated stages from the native
  // observation. Rollouts and updates supply the recorded actual stage.
  const actualStage = stage ?? Math.round(state[1] * 35)
  const split = optionResidualSplit(state, actualStage)
  if (!split) return alternatives(model, context, options, targetTemperature, greedyTargetMix, priorInput)
  const reference = pack.reference
  const referenceKinds = new Map<Kind, number>()
  const referenceRows = alternatives(reference, featuresForState(reference, state, extra), options, 1, 0,
    reference.preparationActionPrior ? encoderInput(reference, state, extra) : undefined, undefined, referenceKinds)
  const logits = frozenOptionLogits(pack[split], state, extra, actualStage, options, referenceRows.map(row => row.probability),
    model.optionReadout?.[split], readoutCapture !== undefined, targetKind)
  if (readoutCapture) {
    readoutCapture.split = split
    readoutCapture.features = logits.readoutFeatures
  }
  return alternatives(model, context, options, targetTemperature, greedyTargetMix, priorInput,
    { ...logits, referenceKinds, referenceRows })
}

function logitDerivative(row: ActionRow, selected: boolean, chosen: ActionRow, targetTemperature: number) {
  if (row.conditional === undefined) return Number(selected) - row.probability
  const base = row.originalProbability!
  if (row.index !== chosen.index) return -base
  // Inside a stable argmax region, only the sampled part of the mixture contributes a target derivative.
  return base / row.kindMass! - base +
    (chosen.samplingFraction ?? 1) * (Number(selected) - row.conditional) / targetTemperature
}

function jointFeatures(context: number[], row: Pick<ActionRow, "detail" | "interactions" | "entities" | "entityInteractions">) {
  return context.concat(row.detail, row.interactions, row.entities, row.entityInteractions)
}

export function rankOptions(model: Learner, state: number[], options: Option[], extra?: number[], greedyTargetMix = 0, stage?: number) {
  return scoreOptions(model, state, featuresForState(model, state, extra), options, 1, greedyTargetMix, extra, stage).map((row, index) => ({
    index, kind: options[index].kind, prior: row.probability
  })).sort((a, b) => b.prior - a.prior)
}

export function imitationMenuProbabilities(model: Learner, state: number[], options: Option[], targetKind: Kind,
  extra?: number[], stage?: number) {
  if (!model.factorizedActions) throw new Error("Imitation fitting requires kind and target probabilities.")
  // Kind mass is independent of the target logits. Only the teacher's kind
  // needs conditional probabilities during supervised training and scoring.
  const rows = scoreOptions(model, state, featuresForState(model, state, extra), options, 1, 0, extra, stage,
    undefined, undefined, targetKind)
  return rows.map(row => ({ kindMass: row.kindMass!, target: row.conditional! }))
}

export function onlyOptionReadoutsUpdated(parent: Learner, proposal: Learner, both: boolean): Learner {
  if (!parent.optionReadout || !proposal.optionReadout) throw new Error("The readout-only update requires option readout heads.")
  return { ...parent, updates: proposal.updates, critic: proposal.critic,
    optionReadout: { early: both ? proposal.optionReadout.early : parent.optionReadout.early, late: proposal.optionReadout.late } }
}

export function prepareLateReadoutDistribution(model: Learner, state: number[], options: Option[], extra: number[] | undefined, stage: number) {
  if (!model.optionReadout || !model.factorizedActions) throw new Error("Late calibration requires a factorized option readout.")
  return prepareOptionReadoutDistribution(model, state, options, extra, stage, "late")
}

export function prepareOptionReadoutDistribution(model: Learner, state: number[], options: Option[],
  extra: number[] | undefined, stage: number, split: keyof OptionReadout) {
  if (!model.optionReadout || !model.factorizedActions) throw new Error("Calibration requires a factorized option readout.")
  if (options.length < 2 || optionResidualSplit(state, stage) !== split) return
  const capture: ReadoutCapture = {}
  const rows = scoreOptions(model, state, featuresForState(model, state, extra), options, 1, 0, extra, stage, undefined, capture)
  const groups = new Map<number, {
    mass: number; features: number[]; targets: { probability: number; features: number[] }[]
  }>()
  for (const [index, row] of rows.entries()) {
    let group = groups.get(row.index)
    if (!group) {
      group = { mass: row.kindMass!, features: capture.features!.kind[row.index], targets: [] }
      groups.set(row.index, group)
    }
    group.targets.push({ probability: row.conditional!, features: capture.features!.target[index] })
  }
  const prior = model.optionReadout[split]
  return (next: typeof prior) => {
    let mass = 0
    let mean = 0
    let conditionalKl = 0
    for (const [kind, group] of groups) {
      const change = dotDifference(prior.kind[kind], next.kind[kind], group.features)
      mass += group.mass * Math.exp(change)
      mean += group.mass * change
      let targetMass = 0
      let targetMean = 0
      for (const target of group.targets) {
        const targetChange = dotDifference(prior.target[kind], next.target[kind], target.features)
        targetMass += target.probability * Math.exp(targetChange)
        targetMean += target.probability * targetChange
      }
      conditionalKl += group.mass * (Math.log(targetMass) - targetMean)
    }
    return Math.max(0, Math.log(mass) - mean + conditionalKl)
  }
}

function dotDifference(before: number[], after: number[], features: number[]) {
  let value = 0
  for (let index = 0; index < features.length; index++) value += (after[index] - before[index]) * features[index]
  return value
}

const steeringDeviation = 1

function steeringMean(model: Learner, features: number[]): Steering {
  return [dot(features, model.steering[0]), dot(features, model.steering[1])]
}

export function steeringFor(model: Learner, state: number[], options: Option[], index: number, extra?: number[]): Steering {
  const context = featuresForState(model, state, extra)
  return steeringMean(model, jointFeatures(context,
    alternatives(model, context, options, 1, 0, model.preparationActionPrior ? encoderInput(model, state, extra) : undefined)[index]))
}

function actionLogProbability(model: Learner, context: number[], row: ActionRow, steering?: Steering) {
  let logProbability = Math.log(Math.max(Number.MIN_VALUE, row.probability))
  if (steering) {
    const mean = steeringMean(model, jointFeatures(context, row))
    for (let i = 0; i < steering.length; i++) logProbability -= (steering[i] - mean[i]) ** 2 / (2 * steeringDeviation ** 2)
  }
  return logProbability
}

type CachedReadoutScore = {
  tape: Float64Array; kindStart: number; kindEnd: number; targetEnd: number;
  chosenKind: number; chosenPosition: number; samplingFraction: number; split: keyof OptionReadout;
}
const readoutScores = new WeakMap<Decision, CachedReadoutScore>()
const readoutScoreCacheBytes = 16 * 1024 * 1024
const maxCapturedMenus = 4096

export function createReadoutScoreCache() {
  return { tape: new Float64Array(readoutScoreCacheBytes / Float64Array.BYTES_PER_ELEMENT), cursor: 0, recorded: 0 }
}
type ReadoutScoreCache = ReturnType<typeof createReadoutScoreCache>

function retainReadoutScore(cache: ReadoutScoreCache, decision: Decision, rows: ActionRow[], capture: ReadoutCapture, ranked: boolean) {
  if (!capture.split || !capture.features) return
  const chosenKind = rows[decision.chosen].index
  const sampledFraction = ranked ? 0 : rows[decision.chosen].samplingFraction ?? 1
  const groups = new Map<number, number>()
  let targets = 0
  for (const row of rows) {
    groups.set(row.index, row.kindMass!)
    if (sampledFraction && row.index === chosenKind) targets++
  }
  const kindWidth = capture.features.kind[chosenKind].length
  const targetWidth = capture.features.target[decision.chosen].length
  const kindStart = cache.cursor
  const kindEnd = kindStart + groups.size * (2 + kindWidth)
  const targetEnd = kindEnd + targets * (1 + targetWidth)
  // Missing entries fall back to scoring the original options. Keep the
  // probabilities and feature rows in their original Float64 addition order.
  if (targetEnd > cache.tape.length || cache.recorded >= maxCapturedMenus) return
  let position = kindStart
  for (const [kind, mass] of groups) {
    cache.tape[position++] = kind
    cache.tape[position++] = mass
    cache.tape.set(capture.features.kind[kind], position)
    position += kindWidth
  }
  let chosenPosition = -1
  if (targets) for (const [index, row] of rows.entries()) {
    if (row.index !== chosenKind) continue
    if (index === decision.chosen) chosenPosition = position
    cache.tape[position++] = row.conditional!
    cache.tape.set(capture.features.target[index], position)
    position += targetWidth
  }
  if (position !== targetEnd) throw new Error("Corrupt readout score tape.")
  cache.cursor = targetEnd
  cache.recorded++
  readoutScores.set(decision, { tape: cache.tape, kindStart, kindEnd, targetEnd, chosenKind, chosenPosition,
    samplingFraction: sampledFraction, split: capture.split })
}

function accumulateReadoutScore(score: CachedReadoutScore, readout: OptionReadout[keyof OptionReadout],
  actorWeight: number, targetTemperature: number) {
  const { tape, kindStart, kindEnd, targetEnd, chosenKind, chosenPosition, samplingFraction } = score
  let position = kindStart
  while (position < kindEnd) {
    const kind = tape[position++]
    const weight = actorWeight * (Number(kind === chosenKind) - tape[position++])
    const row = readout.kind[kind]
    for (let i = 0; i < row.length; i++) {
      if (weight !== 0) row[i] += weight * tape[position]
      position++
    }
  }
  const target = readout.target[chosenKind]
  while (position < targetEnd) {
    const selected = position === chosenPosition
    // Match the generic gradient's multiplication and addition order.
    const weight = actorWeight * samplingFraction * (Number(selected) - tape[position++]) / targetTemperature
    for (let i = 0; i < target.length; i++) {
      if (weight !== 0) target[i] += weight * tape[position]
      position++
    }
  }
}

export function actorFor(model: Learner, random?: () => number, decisions?: Decision[], stage?: () => number,
  bestWithinKind = false, targetTemperature = 1, criticInput?: () => number[], kindTemperature = 1, greedyTargetMix = 0,
  trainRankedTargets = false, scoreCache?: ReadoutScoreCache): PrepActor {
  if ((bestWithinKind || kindTemperature !== 1) && decisions) throw new Error("Alternative decoding is for evaluation only.")
  if (trainRankedTargets && (!decisions || !random || !model.factorizedActions || targetTemperature !== 1 || greedyTargetMix)) {
    throw new Error("Ranked-target training requires factorized actions and ordinary stochastic kind sampling.")
  }
  const recordedTargetMix = trainRankedTargets ? 1 : greedyTargetMix
  return (state, options, record = true) => {
    if (options.length === 1 && options[0].kind !== "steer") return { index: 0 }
    const extra = criticInput?.()
    const context = featuresForState(model, state, extra)
    const actualStage = model.optionResidual ? stage?.() : undefined
    const capture = scoreCache && decisions && record && scoreCache.cursor < scoreCache.tape.length &&
      scoreCache.recorded < maxCapturedMenus && optionResidualSplit(state, actualStage ?? Math.round(state[1] * 35)) ? {} : undefined
    const rows = scoreOptions(model, state, context, options, targetTemperature, greedyTargetMix, extra, actualStage, undefined, capture)
    let probabilities: number[] | undefined
    if (kindTemperature !== 1) {
      const masses = Array<number>(kinds.length).fill(0)
      for (const row of rows) masses[row.index] += row.probability
      const tempered = masses.map(mass => mass ** (1 / kindTemperature))
      const total = tempered.reduce((sum, mass) => sum + mass, 0)
      probabilities = rows.map(row => masses[row.index] > 0
        ? row.probability / masses[row.index] * tempered[row.index] / total : 0)
    }
    let chosen = rows.reduce((best, row, index) =>
      (probabilities?.[index] ?? row.probability) > (probabilities?.[best] ?? rows[best].probability) ? index : best, 0)
    if (random) {
      let remaining = random()
      chosen = rows.length - 1
      for (const [index, row] of rows.entries()) {
        remaining -= probabilities?.[index] ?? row.probability
        if (remaining < 0) { chosen = index; break }
      }
    }
    if (bestWithinKind || trainRankedTargets) {
      const kind = options[chosen].kind
      // Keep the learned probability of choosing this action kind. Use its highest-ranked legal target.
      chosen = rows.reduce((best, row, index) =>
        options[index].kind === kind && row.probability > rows[best].probability ? index : best, chosen)
    }
    let steering: Steering | undefined
    if (options[chosen].kind === "steer") {
      steering = steeringMean(model, jointFeatures(context, rows[chosen]))
      if (random) {
        const radius = steeringDeviation * Math.sqrt(-2 * Math.log(Math.max(Number.EPSILON, random())))
        const angle = 2 * Math.PI * random()
        steering[0] += radius * Math.cos(angle)
        steering[1] += radius * Math.sin(angle)
      }
    }
    if (decisions && record) {
      const chosenRow = rows[chosen]
      // Train the sampled kind and keep the benchmark's target projection and tie behavior.
      const sampledRow = trainRankedTargets ? { ...chosenRow, probability: chosenRow.kindMass! } : chosenRow
      decisions.push({ state, options, chosen, steering,
        ...(targetTemperature !== 1 ? { targetTemperature } : {}),
        ...(recordedTargetMix ? { greedyTargetMix: recordedTargetMix } : {}),
        ...(extra ? { criticInput: extra } : {}),
        stage: model.optionResidual ? actualStage : stage?.(), logProbability: actionLogProbability(model, context, sampledRow, steering),
        value: Math.tanh(dot(featuresForValue(model, context, extra), model.critic)) })
      if (capture && scoreCache) retainReadoutScore(scoreCache, decisions.at(-1)!, rows, capture, trainRankedTargets)
    }
    return { index: chosen, steering }
  }
}

type PolicyMenu = Pick<Decision, "state" | "options" | "criticInput" | "stage" | "targetTemperature" | "greedyTargetMix">
type PolicySample = {
  decision: PolicyMenu
  probabilities: number[]
  steering: (Steering | undefined)[]
}

function samplePolicy(model: Learner, decisions: PolicyMenu[]): PolicySample[] {
  const count = Math.min(512, decisions.length)
  return Array.from({ length: count }, (_, index) => {
    const decision = decisions[Math.floor((index + .5) * decisions.length / count)]
    const context = featuresForState(model, decision.state, decision.criticInput)
    const rows = scoreOptions(model, decision.state, context, decision.options, decision.targetTemperature, decision.greedyTargetMix,
      decision.criticInput, decision.stage)
    return {
      decision,
      probabilities: rows.map(row => row.probability),
      steering: rows.map((row, option) => decision.options[option].kind === "steer"
        ? steeringMean(model, jointFeatures(context, row)) : undefined),
    }
  })
}

function policyDivergence(candidate: Learner, samples: PolicySample[]) {
  let divergence = 0
  for (const { decision, probabilities, steering } of samples) {
    const context = featuresForState(candidate, decision.state, decision.criticInput)
    const rows = scoreOptions(candidate, decision.state, context, decision.options, decision.targetTemperature, decision.greedyTargetMix,
      decision.criticInput, decision.stage)
    for (const [index, row] of rows.entries()) {
      const probability = probabilities[index]
      if (!probability) continue
      let conditional = 0
      const previous = steering[index]
      if (previous) {
        const next = steeringMean(candidate, jointFeatures(context, row))
        conditional = previous.reduce((sum, mean, axis) => sum + (mean - next[axis]) ** 2, 0) / (2 * steeringDeviation ** 2)
      }
      divergence += probability * (Math.log(probability / Math.max(Number.MIN_VALUE, row.probability)) + conditional)
    }
  }
  return Math.max(0, divergence / samples.length)
}

export function policyMenuDivergence(model: Learner, candidate: Learner, menus: PolicyMenu[]) {
  if (!menus.length) throw new Error("Policy divergence requires native menus.")
  return policyDivergence(candidate, samplePolicy(model, menus))
}

function constrainedUpdate(model: Learner, gradient: Learner, step: number, samples: PolicySample[], targetKl: number,
  readoutOnly = false) {
  // Backtrack against the original rollout distribution across all optimizer epochs.
  for (let scale = readoutOnly ? 2 ** 20 : 32; scale >= 1 / 32; scale /= 2) {
    const proposal = applyLearnerGradient(model, gradient, step * Math.min(1, scale), Math.max(1, scale))
    const candidate = readoutOnly ? { ...model, optionReadout: proposal.optionReadout } : proposal
    const policyKl = policyDivergence(candidate, samples)
    if (policyKl <= targetKl) return { model: candidate, policyKl, actorStepScale: scale }
  }
  return { model, policyKl: policyDivergence(model, samples), actorStepScale: 0 }
}

export function phaseBalancedDecisionWeights(decisions: Decision[], balancePreparationStates = false) {
  const windows = decisions.map(({ stage, state, strategy, draft }) => {
    if (stage === undefined) throw new Error("Phase balancing requires rollout stage numbers.")
    return stage + "/" + (draft ? "draft" : strategy === undefined ? state[16] : "strategy")
  })
  const totals = new Map<string, number>()
  for (const window of windows) totals.set(window, (totals.get(window) ?? 0) + 1)
  if (!balancePreparationStates) return windows.map(window => 1 / totals.get(window)!)

  const preparation = new Map<string, Map<number, number>>()
  for (const [index, { state, strategy, draft, preparationState }] of decisions.entries()) {
    if (state[16] !== 0 || strategy !== undefined || draft) continue
    if (preparationState === undefined || !Number.isSafeInteger(preparationState) || preparationState < 0) {
      throw new Error("Preparation state balancing requires native state groups on all recorded PICK decisions.")
    }
    const window = windows[index]
    let groups = preparation.get(window)
    if (!groups) preparation.set(window, groups = new Map())
    groups.set(preparationState, (groups.get(preparationState) ?? 0) + 1)
  }
  return windows.map((window, index) => {
    const groups = preparation.get(window)
    return groups ? 1 / (groups.size * groups.get(decisions[index].preparationState!)!) : 1 / totals.get(window)!
  })
}

/** Terminal placement supplies the return. Optional round feedback adds a native PvP outcome target. */
export function reinforce(model: Learner, episodes: Episode[], rate = 0.18, epochs = 1, trace = 1, balancePhases = false, captureGradient = false, targetKl = 0, roundFeedback = 0, decisionTrace = 1, earlyTerminalThrough = 0, terminalCritic = false, stopCriticEncoder = false, advantageExponential = false, balancePreparationStates = false, stage20TownEconomyOnly = false, earlyMarketOnly = false, scopedReadoutGradients = false) {
  if (scopedReadoutGradients && (!model.optionReadout || !model.factorizedActions || model.moveVisitReadout ||
      (!captureGradient && !targetKl) || epochs !== 1 || decisionTrace !== 1 ||
      trace !== 1 && (!terminalCritic || roundFeedback || episodes.some(episode => episode.craftOpponentScore !== undefined)) ||
      stage20TownEconomyOnly || earlyMarketOnly || episodes.some(episode => episode.frozenOpponentScore !== undefined))) {
    throw new Error("Scoped readout gradients require one-pass factorized rollouts with terminal critic targets for stage traces.")
  }
  if (earlyMarketOnly) {
    if (!model.earlyMarket || stage20TownEconomyOnly || epochs !== 1 || trace !== 1 || decisionTrace !== 1 ||
        targetKl || roundFeedback || earlyTerminalThrough || terminalCritic || stopCriticEncoder || advantageExponential ||
        balancePreparationStates || episodes.some(episode => episode.frozenOpponentScore !== undefined)) {
      throw new Error("Early market optimization requires unshaped terminal placement and an explicit head.")
    }
    return reinforceEarlyMarket(model, episodes, rate, captureGradient)
  }
  if (stage20TownEconomyOnly) {
    if (!model.stage20TownEconomy || epochs !== 1 || trace !== 1 || decisionTrace !== 1 || targetKl || roundFeedback ||
        earlyTerminalThrough || terminalCritic || stopCriticEncoder || advantageExponential || balancePreparationStates) {
      throw new Error("Stage 20 town economy training requires its head and one unshaped terminal update.")
    }
    return reinforceStage20TownEconomy(model, episodes, rate, captureGradient)
  }
  const initialUpdate = model.updates
  if (balancePreparationStates && !balancePhases) throw new Error("Preparation state balancing requires phase balancing.")
  if (targetKl && captureGradient) throw new Error("KL backtracking requires local rollout observations.")
  if (captureGradient && epochs !== 1) throw new Error("A gradient shard must use one synchronized update.")
  if (advantageExponential && (epochs !== 1 || targetKl || trace !== 1 || decisionTrace !== 1 ||
      roundFeedback || earlyTerminalThrough || episodes.some(episode => episode.frozenOpponentScore !== undefined))) {
    throw new Error("Exponential actor advantages require one epoch and terminal placement credit without KL backtracking.")
  }
  const training = episodes.map(episode => {
    const placementReward = (4.5 - episode.place) / 3.5
    const opponentScore = episode.craftOpponentScore ?? episode.frozenOpponentScore
    const reward = opponentScore === undefined ? placementReward : (placementReward + (2 * opponentScore - 1)) / 2
    const targets = Array<number>(episode.decisions.length).fill(reward)
    if (decisionTrace < 1 && trace === 1) {
      let nextValue = reward
      let advantage = 0
      for (let index = episode.decisions.length - 1; index >= 0; index--) {
        const { value, stage } = episode.decisions[index]
        if (value === undefined) throw new Error("Decision traces require rollout values.")
        advantage = nextValue - value + decisionTrace * advantage
        if (earlyTerminalThrough && stage === undefined) throw new Error("Early terminal targets require stage numbers.")
        targets[index] = earlyTerminalThrough && stage! <= earlyTerminalThrough ? reward : value + advantage
        nextValue = value
      }
    } else if (trace < 1) {
      let end = episode.decisions.length
      let target = reward
      while (end > 0) {
        const stage = episode.decisions[end - 1].stage
        if (stage === undefined) throw new Error("Stage traces require rollout stage numbers.")
        let start = end - 1
        while (start > 0 && episode.decisions[start - 1].stage === stage) start--
        targets.fill(target, start, end)
        if (start > 0) {
          const nextValue = episode.decisions[start].value
          const previousStage = episode.decisions[start - 1].stage
          if (nextValue === undefined || previousStage === undefined || previousStage >= stage) {
            throw new Error("Invalid stage trace.")
          }
          const weight = trace ** (stage - previousStage)
          target = (1 - weight) * nextValue + weight * target
        }
        end = start
      }
      if (decisionTrace < 1) {
        // Bootstrap within preparation while preserving the stage return at the end of the turn.
        for (let index = episode.decisions.length - 2; index >= 0; index--) {
          const current = episode.decisions[index]
          const next = episode.decisions[index + 1]
          if (current.state[16] !== 0 || next.state[16] !== 0 || current.stage !== next.stage) continue
          if (next.value === undefined) throw new Error("Preparation traces require rollout values.")
          targets[index] = (1 - decisionTrace) * next.value + decisionTrace * targets[index + 1]
        }
      }
    }
    if (roundFeedback && episode.rounds?.length) {
      const rounds = new Map(episode.rounds)
      for (const [index, decision] of episode.decisions.entries()) {
        // Preparation changes the fighting board. Combat actions generally affect later rounds.
        const round = decision.stage === undefined || decision.state[16] !== 0
          ? undefined : rounds.get(decision.stage)
        if (round !== undefined) targets[index] += roundFeedback * (round - targets[index])
      }
    }
    const weights = balancePhases ? phaseBalancedDecisionWeights(episode.decisions, balancePreparationStates) : undefined
    return { ...episode, reward, targets, weights }
  })
  const samples = targetKl ? samplePolicy(model, episodes.flatMap(episode => episode.decisions)) : undefined
  let result = policyUpdate(model, training, rate, epochs > 1, captureGradient, samples, targetKl,
    terminalCritic || scopedReadoutGradients && roundFeedback > 0, stopCriticEncoder, advantageExponential, scopedReadoutGradients)
  for (let epoch = 1; epoch < epochs; epoch++) result = policyUpdate(result.model, training, rate, true, false, samples, targetKl, terminalCritic, stopCriticEncoder)
  return { ...result, model: { ...result.model, updates: initialUpdate + 1 } }
}

function emptyGradient(model?: Learner) {
  let gradient = network()
  if (model?.kindOptions) gradient = expandKindOptions(gradient)
  if (model?.moveIntents) gradient = expandMoveIntents(gradient)
  if (model?.lateBoardEffects) gradient = expandLateBoardEffects(gradient)
  if (model?.optionReadout) gradient.optionReadout = zeroOptionReadout()
  if (model?.moveVisitReadout) gradient.moveVisitReadout = zeroMoveVisit()
  if (model?.stage20TownEconomy) gradient.stage20TownEconomy = zeroTownEconomy()
  if (model?.earlyMarket) gradient.earlyMarket = zeroMarket()
  if (model && usesExpandedCritic(model)) gradient = expandCritic(gradient)
  if (model && usesExpandedObservation(model)) gradient = expandPolicyObservation(gradient)
  if (model?.preparationHistory) gradient = expandPreparationHistory(gradient)
  if (model && usesEntityObservation(model)) gradient = expandEntityObservation(gradient)
  return gradient
}

function reinforceEarlyMarket(model: Learner, episodes: Episode[], rate: number, captureGradient: boolean) {
  const gradient = emptyGradient(model)
  const head = gradient.earlyMarket!
  let weight = 0, decisions = 0, reward = 0
  for (const episode of episodes) {
    const terminal = (4.5 - episode.place) / 3.5
    reward += terminal
    const eligible = episode.decisions.filter(decision => decision.state[16] === -1 &&
      inEarlyMarketScope(decision.stage ?? -1, GamePhaseState.FIGHT) && decision.options.some(option => option.earlyMarket))
    if (!eligible.length) continue
    weight++
    decisions += eligible.length
    for (const { state, options, chosen, criticInput, stage, actorTarget, targetTemperature = 1, greedyTargetMix = 0 } of eligible) {
      if (actorTarget || !Number.isFinite(greedyTargetMix) || greedyTargetMix < 0 || greedyTargetMix >= 1 ||
          !Number.isFinite(targetTemperature) || targetTemperature <= 0 || greedyTargetMix > 0 && targetTemperature !== 1) {
        throw new Error("Early market gradients require stochastic native targets.")
      }
      const context = featuresForState(model, state, criticInput)
      const rows = scoreOptions(model, state, context, options, targetTemperature, greedyTargetMix, criticInput, stage)
      const baseline = Math.tanh(dot(featuresForValue(model, context, criticInput), model.critic))
      const credit = (terminal - baseline) / eligible.length
      const selectedKind = options[chosen].kind
      for (const kind of marketKinds) {
        const features = marketAggregate(options, kind)
        if (!features) continue
        const member = options.findIndex(option => option.kind === kind)
        const signal = credit * (Number(kind === selectedKind) - rows[member].kindMass!)
        features.forEach((feature, i) => { head[kind].kind[i] += signal * feature })
      }
      if (selectedKind !== "buy" && selectedKind !== "remove") continue
      // Only the stochastic part of the selected target supplies a derivative
      // inside a stable argmax.
      const targetCredit = credit * (rows[chosen].samplingFraction ?? 1) / targetTemperature
      for (const [index, option] of options.entries()) {
        if (option.kind !== selectedKind || !option.earlyMarket) continue
        const signal = targetCredit * (Number(index === chosen) - rows[index].conditional!)
        option.earlyMarket.forEach((feature, i) => { head[selectedKind].target[i] += signal * feature })
      }
    }
  }
  const trained = applyLearnerGradient(model, gradient, rate / Math.max(1, weight), 1, false, true)
  return { model: trained, gradientBatch: captureGradient ? { gradient, weight } : undefined,
    decisions, effectiveDecisions: weight, episodes: episodes.length, meanReward: reward / Math.max(1, episodes.length),
    baselineLoss: 0, clipFraction: 0 }
}

function reinforceStage20TownEconomy(model: Learner, episodes: Episode[], rate: number, captureGradient: boolean) {
  const gradient = emptyGradient(model)
  let weight = 0
  let decisions = 0
  let reward = 0
  for (const episode of episodes) {
    const advantage = episode.frozenOpponentScore === undefined ? (4.5 - episode.place) / 3.5
      : 2 * episode.frozenOpponentScore - 1
    reward += advantage
    const towns = episode.decisions.filter(decision => decision.stage !== undefined && decision.state[16] === 1 &&
      inTownEconomyScope(decision.stage, GamePhaseState.TOWN, model) &&
      decision.options.some(option => option.stage20TownEconomy))
    if (!towns.length) continue
    weight++
    decisions += towns.length
    const scale = advantage / towns.length
    for (const { state, options, chosen, criticInput, stage } of towns) {
      const native = scoreOptions(model, state, featuresForState(model, state, criticInput), options, 1, 0, criticInput, stage)
      for (const [index, kind] of economicKinds.entries()) {
        const option = options.findIndex(option => option.kind === kind && option.stage20TownEconomy)
        if (option < 0) continue
        const error = Number(options[chosen].kind === kind) - native[option].kindMass!
        options[option].stage20TownEconomy!.forEach((feature, column) => {
          gradient.stage20TownEconomy![index][column] += error * feature * scale
        })
      }
    }
  }
  const trained = applyLearnerGradient(model, gradient, rate / Math.max(1, weight), 1, true)
  return { model: trained, gradientBatch: captureGradient ? { gradient, weight } : undefined,
    decisions, effectiveDecisions: weight, episodes: episodes.length, meanReward: reward / Math.max(1, episodes.length),
    baselineLoss: 0, clipFraction: 0 }
}

function policyUpdate(model: Learner, episodes: (Episode & { reward: number; targets: number[]; weights?: number[] })[], rate: number, clipped: boolean, captureGradient = false, samples?: PolicySample[], targetKl = 0, terminalCritic = false, stopCriticEncoder = false, advantageExponential = false, scopedReadoutGradients = false) {
  const gradient = emptyGradient(model)
  let decisions = 0
  let effectiveDecisions = 0
  let baselineLoss = 0
  let rewardTotal = 0
  let clippedActions = 0
  for (const episode of episodes) {
    rewardTotal += episode.reward
    for (const [index, decision] of episode.decisions.entries()) {
      const { state, options, chosen, steering, logProbability, value: oldValue, actorWeight: decisionWeight,
        targetTemperature = 1, greedyTargetMix = 0, actorTarget } = decision
      const target = episode.targets[index]
      const sampleWeight = episode.weights?.[index] ?? 1
      effectiveDecisions += sampleWeight
      decisions++
      const context = featuresForState(model, state, decision.criticInput)
      const valueFeatures = featuresForValue(model, context, decision.criticInput)
      const value = Math.tanh(dot(valueFeatures, model.critic))
      const valueError = target - value
      // The actor can bootstrap its credit while the critic learns from observed placement.
      const criticError = episode.craftOpponentScore !== undefined ? (4.5 - episode.place) / 3.5 - value
        : terminalCritic ? episode.reward - value : valueError
      baselineLoss += sampleWeight * criticError ** 2
      const criticWeight = actorTarget ? 0 : sampleWeight * criticError * (1 - value ** 2)
      valueFeatures.forEach((feature, index) => { gradient.critic[index] += criticWeight * feature })
      if (scopedReadoutGradients && (options.length < 2 ||
          !optionResidualSplit(state, decision.stage ?? Math.round(state[1] * 35)))) continue
      const cached = scopedReadoutGradients && !actorTarget ? readoutScores.get(decision) : undefined
      if (cached) {
        const signal = advantageExponential ? 0.5 * Math.expm1(clamp(valueError / 0.5, -4, 2)) : valueError
        const credit = signal * (sampleWeight * (decisionWeight ?? 1))
        accumulateReadoutScore(cached, gradient.optionReadout![cached.split], credit, targetTemperature)
        readoutScores.delete(decision)
        continue
      }
      const hiddenGradient = scopedReadoutGradients ? [] :
        Array.from({ length: hiddenSize }, (_, i) => stopCriticEncoder ? 0 : criticWeight * model.critic[stateSize + i])
      const input = encoderInput(model, state, decision.criticInput)
      const readoutCapture: ReadoutCapture | undefined = model.optionReadout ? {} : undefined
      const rows = scoreOptions(model, state, context, options, targetTemperature, greedyTargetMix, decision.criticInput,
        decision.stage, input, readoutCapture)
      const readout = readoutCapture?.split ? gradient.optionReadout![readoutCapture.split] : undefined
      let actorWeight = advantageExponential ? 0.5 * Math.expm1(clamp(valueError / 0.5, -4, 2)) : valueError
      if (clipped) {
        if (oldValue === undefined || logProbability === undefined) throw new Error("PPO requires recorded rollout probabilities.")
        const advantage = target - oldValue
        const ratio = Math.exp(clamp(actionLogProbability(model, context, rows[chosen], steering) - logProbability, -20, 20))
        const outside = advantage >= 0 ? ratio > 1.2 : ratio < 0.8
        if (outside) clippedActions++
        actorWeight = outside ? 0 : advantage * ratio
      }
      actorWeight *= sampleWeight * (decisionWeight ?? 1)
      const kindWeights = new Map<number, number>()
      const evidenceByKind = !scopedReadoutGradients && gradient.kindOptions ? new Map<number, number[]>() : undefined
      const moveIntentWeights = !scopedReadoutGradients && gradient.moveIntents ? Array<number>(moveIntentCount).fill(0) : undefined
      const targetMasses = new Map<number, number>()
      if (model.factorizedActions && actorTarget) rows.forEach((row, index) => {
        targetMasses.set(row.index, (targetMasses.get(row.index) ?? 0) + actorTarget[index])
      })
      rows.forEach((row, index) => {
        if (evidenceByKind && row.kindFeatures) evidenceByKind.set(row.index, row.kindFeatures)
        let weight: number
        if (model.factorizedActions) {
          const sameKind = row.index === rows[chosen].index
          const targetMass = actorTarget ? targetMasses.get(row.index)! : Number(sameKind)
          kindWeights.set(row.index, (actorTarget ? sampleWeight : actorWeight) * (targetMass - row.kindMass!))
          weight = actorTarget ? sampleWeight * (actorTarget[index] - targetMass * row.conditional!)
            : sameKind ? actorWeight * (rows[chosen].samplingFraction ?? 1) *
              (Number(index === chosen) - row.conditional!) / targetTemperature : 0
        } else {
          weight = actorTarget ? sampleWeight * (actorTarget[index] - row.probability)
            : actorWeight * logitDerivative(row, index === chosen, rows[chosen], targetTemperature)
          kindWeights.set(row.index, (kindWeights.get(row.index) ?? 0) + weight)
        }
        if (readout && weight !== 0) {
          const weights = readout.target[row.index]
          readoutCapture!.features!.target[index].forEach((feature, i) => { weights[i] += weight * feature })
        }
        if (scopedReadoutGradients) return
        if (row.moveVisit && weight !== 0) {
          const readoutGradient = gradient.moveVisitReadout![row.moveVisit.head]
          row.moveVisit.features.forEach((feature, i) => { readoutGradient[i] += weight * feature })
        }
        const actor = model.actor[row.index]
        const actorGradient = gradient.actor[row.index]
        for (let i = 0; i < detailSize; i++) {
          actorGradient[contextSize + i] += weight * row.detail[i]
          actorGradient[contextSize + detailSize + i] += weight * row.interactions[i]
          hiddenGradient[i] += weight * row.detail[i] * actor[contextSize + detailSize + i]
        }
        for (let i = 0; i < row.entities.length; i++) {
          actorGradient[width + i] += weight * row.entities[i]
          actorGradient[width + entitySize + i] += weight * row.entityInteractions[i]
          hiddenGradient[i] += weight * row.entities[i] * actor[width + entitySize + i]
        }
        for (const token of row.tokens) gradient.identity[row.index][token] += weight / row.tokens.length
        if (row.moveIntent !== undefined) moveIntentWeights![row.moveIntent] += weight
        if (row.lateBoard && weight !== 0) {
          const { kind, effects } = row.lateBoard
          const head = model.lateBoardEffects![kind]
          const headGradient = gradient.lateBoardEffects![kind]
          for (let i = 0; i < lateBoardSize; i++) {
            const signal = weight * effects[i]
            headGradient[i] += signal
            headGradient[lateBoardSize + i] += signal * context[stateSize + i]
            hiddenGradient[i] += signal * head[lateBoardSize + i]
          }
        }
      })
      if (moveIntentWeights) for (const [intent, weight] of moveIntentWeights.entries()) {
        if (weight === 0) continue
        const head = model.moveIntents![intent]
        const headGradient = gradient.moveIntents![intent]
        context.forEach((feature, index) => { headGradient[index] += weight * feature })
        for (let i = 0; i < hiddenSize; i++) hiddenGradient[i] += weight * head[stateSize + i]
      }
      for (const [kind, weight] of kindWeights) {
        if (readout && weight !== 0) {
          const weights = readout.kind[kind]
          readoutCapture!.features!.kind[kind].forEach((feature, i) => { weights[i] += weight * feature })
        }
        if (scopedReadoutGradients) continue
        context.forEach((feature, i) => { gradient.actor[kind][i] += weight * feature })
        if (gradient.kindOptions) evidenceByKind!.get(kind)!.forEach((feature, i) => {
          gradient.kindOptions![kind][i] += weight * feature
        })
        for (let i = 0; i < hiddenSize; i++) {
          const reference = state[16] === 0 ? model.preparationActionPrior?.reference[kind][stateSize + i] ?? 0 : 0
          hiddenGradient[i] += weight * (model.actor[kind][stateSize + i] - reference)
        }
      }
      if (scopedReadoutGradients) continue
      if (steering) {
        const row = rows[chosen]
        const features = jointFeatures(context, row)
        const detail = row.detail
        const mean = steeringMean(model, features)
        steering.forEach((sample, axis) => {
          const weight = actorWeight * (sample - mean[axis]) / steeringDeviation ** 2
          const head = model.steering[axis]
          features.forEach((feature, column) => { gradient.steering[axis][column] += weight * feature })
          for (let i = 0; i < hiddenSize; i++) {
            hiddenGradient[i] += weight * (head[stateSize + i] +
              (i < detailSize ? detail[i] * head[contextSize + detailSize + i] : 0) +
              (i < row.entities.length ? row.entities[i] * head[width + entitySize + i] : 0))
          }
        })
      }
      for (let i = 0; i < hiddenSize; i++) {
        const hiddenWeight = hiddenGradient[i] * (1 - context[stateSize + i] ** 2)
        input.forEach((feature, index) => { gradient.encoder[i][index] += hiddenWeight * feature })
      }
    }
  }
  if (decisions === 0) throw new Error("No native RL decisions in self-play")
  const step = rate / effectiveDecisions
  const update = samples?.length ? constrainedUpdate(model, gradient, step, samples, targetKl, scopedReadoutGradients)
    : { model: applyLearnerGradient(model, gradient, step) }
  return {
    ...update,
    gradientBatch: captureGradient ? { gradient, weight: effectiveDecisions } : undefined,
    decisions, effectiveDecisions: Math.round(effectiveDecisions), episodes: episodes.length, meanReward: rewardTotal / episodes.length,
    baselineLoss: baselineLoss / effectiveDecisions, clipFraction: clippedActions / decisions
  }
}


export function sumLearnerGradients(parts: Learner[]): Learner {
  const total = emptyGradient(parts[0])
  const add = (target: number[], source: number[]) => {
    for (let i = 0; i < target.length; i++) target[i] += source[i]
  }
  for (const part of parts) {
    for (const key of ["encoder", "actor", "identity", "steering"] as const) {
      total[key].forEach((row, index) => add(row, part[key][index]))
    }
    if (total.kindOptions) total.kindOptions.forEach((row, index) => add(row, part.kindOptions![index]))
    if (!!total.moveIntents !== !!part.moveIntents) throw new Error("Mismatched move intent gradients")
    if (total.moveIntents) total.moveIntents.forEach((row, index) => add(row, part.moveIntents![index]))
    if (!!total.lateBoardEffects !== !!part.lateBoardEffects) throw new Error("Mismatched late board effect gradients")
    if (total.lateBoardEffects) total.lateBoardEffects.forEach((row, index) => add(row, part.lateBoardEffects![index]))
    if (!!total.optionReadout !== !!part.optionReadout) throw new Error("Mismatched option readout gradients")
    if (total.optionReadout) for (const split of optionReadoutSplits) for (const head of optionReadoutHeads) {
      total.optionReadout[split][head].forEach((row, index) => add(row, part.optionReadout![split][head][index]))
    }
    if (!!total.moveVisitReadout !== !!part.moveVisitReadout) throw new Error("Mismatched move-visit gradients")
    total.moveVisitReadout?.forEach((row, i) => add(row, part.moveVisitReadout![i]))
    if (!!total.stage20TownEconomy !== !!part.stage20TownEconomy) throw new Error("Mismatched stage 20 town economy gradients")
    total.stage20TownEconomy?.forEach((row, i) => add(row, part.stage20TownEconomy![i]))
    if (!!total.earlyMarket !== !!part.earlyMarket) throw new Error("Mismatched early market gradients")
    if (total.earlyMarket) for (const kind of marketKinds) for (const head of marketHeads) {
      add(total.earlyMarket[kind][head], part.earlyMarket![kind][head])
    }
    add(total.critic, part.critic)
  }
  return total
}

export function applyLearnerGradient(model: Learner, gradient: Learner, step: number, actorScale = 1, stage20TownEconomyOnly = false, earlyMarketOnly = false): Learner {
  const update = (weights: number[], gradients: number[], scale = 1, bound = 5) =>
    weights.map((weight, i) => clamp(weight + step * scale * gradients[i], -bound, bound))
  const matrix = (weights: number[][], gradients: number[][], scale = 1, bound = 5) =>
    weights.map((row, i) => update(row, gradients[i], scale, bound))
  if (!!model.earlyMarket !== !!gradient.earlyMarket) throw new Error("Mismatched early market update")
  if (earlyMarketOnly) {
    if (!model.earlyMarket || stage20TownEconomyOnly) throw new Error("Early market optimizer requires its own head and mode.")
    const earlyMarket = zeroMarket()
    for (const kind of marketKinds) for (const head of marketHeads) {
      earlyMarket[kind][head] = update(model.earlyMarket[kind][head], gradient.earlyMarket![kind][head],
        actorScale, marketWeightLimit)
    }
    return { ...model, updates: model.updates + 1, earlyMarket }
  }
  if (!!model.stage20TownEconomy !== !!gradient.stage20TownEconomy) throw new Error("Mismatched stage 20 town economy update")
  if (stage20TownEconomyOnly) {
    if (!model.stage20TownEconomy) throw new Error("Stage 20 town economy head is missing")
    return { ...model, updates: model.updates + 1,
      stage20TownEconomy: matrix(model.stage20TownEconomy, gradient.stage20TownEconomy!, actorScale, townEconomyWeightLimit) }
  }
  if (!!model.moveVisitReadout !== !!gradient.moveVisitReadout) throw new Error("Mismatched move-visit update")
  if (model.moveVisitReadout) return {
    ...model, updates: model.updates + 1,
    moveVisitReadout: matrix(model.moveVisitReadout, gradient.moveVisitReadout!, actorScale),
    critic: update(model.critic, gradient.critic)
  }
  if (!!model.optionReadout !== !!gradient.optionReadout) throw new Error("Mismatched option readout update")
  const optionReadout = model.optionReadout && zeroOptionReadout()
  if (optionReadout) for (const split of optionReadoutSplits) for (const head of optionReadoutHeads) {
    optionReadout[split][head] = matrix(model.optionReadout![split][head], gradient.optionReadout![split][head], actorScale,
      optionReadoutLimit)
  }
  return { version: 5, updates: model.updates + 1, ...(model.actionEffects ? { actionEffects: true } : {}),
    ...(model.preparationHistory ? { preparationHistory: true } : {}),
    ...(model.factorizedActions ? { factorizedActions: true } : {}),
    ...(model.kindOptions ? { kindOptions: matrix(model.kindOptions, gradient.kindOptions!, actorScale) } : {}),
    ...(model.moveIntents ? { moveIntents: matrix(model.moveIntents, gradient.moveIntents!, actorScale) } : {}),
    ...(model.lateBoardEffects ? { lateBoardEffects: matrix(model.lateBoardEffects, gradient.lateBoardEffects!, actorScale) } : {}),
    ...(model.fightActionPrior ? { fightActionPrior: model.fightActionPrior } : {}),
    ...(model.preparationActionPrior ? { preparationActionPrior: model.preparationActionPrior } : {}),
    ...(model.optionResidual ? { optionResidual: model.optionResidual } : {}),
    ...(model.unitImitation ? { unitImitation: model.unitImitation } : {}),
    ...(model.stage20TownEconomy ? { stage20TownEconomy: model.stage20TownEconomy } : {}),
    ...(model.townEconomyFromStage !== undefined ? { townEconomyFromStage: model.townEconomyFromStage } : {}),
    ...(model.townEconomyThroughStage !== undefined ? { townEconomyThroughStage: model.townEconomyThroughStage } : {}),
    ...(model.stage20PaidBias !== undefined ? { stage20PaidBias: model.stage20PaidBias } : {}),
    ...(model.earlyMarket ? { earlyMarket: model.earlyMarket } : {}),
    ...(optionReadout ? { optionReadout } : {}),
    encoder: matrix(model.encoder, gradient.encoder), actor: matrix(model.actor, gradient.actor, actorScale),
    critic: update(model.critic, gradient.critic), identity: matrix(model.identity, gradient.identity, actorScale),
    steering: matrix(model.steering, gradient.steering, actorScale) }
}
