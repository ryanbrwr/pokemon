import { readFileSync } from "node:fs"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import { ExpTable, ItemStats, SynergyTiersThresholds } from "../.full-upstream/app/config"
import { ItemComponents } from "../.full-upstream/app/types/enum/Item"
import { Stat, GamePhaseState } from "../.full-upstream/app/types/enum/Game"
import { ItemRecipe, SynergyGivenByItem } from "../.full-upstream/app/types/enum/Item"
import { getPokemonData } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { Pkm, PkmDuos, PkmFamily, type PkmDuo } from "../.full-upstream/app/types/enum/Pokemon"
import type { Synergy } from "../.full-upstream/app/types/enum/Synergy"
import { getBuyPrice } from "../.full-upstream/app/models/shop"
import { getMaxTeamSize } from "../.full-upstream/app/utils/board"
import type { Action, TrainingRoom } from "./room"

const kinds = ["advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip", "combine", "town", "lock", "remove", "berry", "catch", "switch", "steer"] as const
type Kind = typeof kinds[number]
export type Option = { kind: Kind; bias?: number; details?: readonly number[]; tokens?: readonly number[]; entities?: readonly number[] }
export type Steering = [number, number]
export type Decision = { state: number[]; options: Option[]; chosen: number; actorWeight?: number; actorTarget?: number[]; strategy?: number; draft?: "keep" | "change"; steering?: Steering; logProbability?: number; value?: number; stage?: number; targetTemperature?: number; criticInput?: number[] }
export type Episode = { place: number; decisions: Decision[]; rounds?: [stage: number, reward: number][] }
export type Learner = {
  version: 5; updates: number; encoder: number[][]; actor: number[][];
  critic: number[]; identity: number[][]; steering: number[][]
}
const stateSize = 18
const previousDetailSize = 16
const detailSize = 24
const hiddenSize = 24
const contextSize = stateSize + hiddenSize
const criticFeatures = 12
const width = contextSize + 2 * detailSize
const entitySize = 16
const entityWidth = width + 2 * entitySize
const identitySize = 512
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
  if ((!canMigrate && model.version !== 5) || !Number.isSafeInteger(model.updates) || model.updates < 0 ||
      !finiteMatrix(model.actor, availableKinds, savedWidth) ||
      !(finiteMatrix(model.encoder, hiddenSize, stateSize) ||
        model.version === 5 && finiteMatrix(model.encoder, hiddenSize, stateSize + criticFeatures)) ||
      !finiteMatrix(model.identity, availableKinds, identitySize) ||
      !(finiteRow(model.critic, contextSize) || model.version === 5 && finiteRow(model.critic, contextSize + criticFeatures)) ||
      (!lacksSteering && !finiteMatrix(model.steering, 2, savedWidth))) {
    throw new Error("Invalid neural RL checkpoint")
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

export type PrepActor = (state: number[], options: Option[]) => { index: number; steering?: Steering }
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

export function actionFeatures(room: TrainingRoom, player: Player, actions: Action[], includeEntities = false): Option[] {
  const units = [...player.board.values()]
  const field = units.filter(unit => unit.positionY > 0)
  const bySquare = new Map(units.map(unit => [unit.positionX + 8 * unit.positionY, unit]))
  const capacity = getMaxTeamSize(player.experienceManager.level, room.state.specialGameRule)
  const roomOnBoard = room.getTeamSize(player.board) < capacity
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
    } else if (kind === "xp") {
      const level = player.experienceManager.level
      const bench = units.filter(unit => unit.positionY === 0 && unit.canBePlaced && unit.doesCountForTeamSize)
      extended = [
        Math.max(0, ...bench.map(unit => unit.stars)) / 3,
        Number(roomOnBoard), player.experienceManager.expNeeded / 72,
        getMaxTeamSize(level + 1, room.state.specialGameRule) / 9,
      ]
    } else if (kind === "reroll" || kind === "lock") {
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
    return { kind, details, ...(ids.length ? { tokens: ids.map(identityToken) } : {}), ...(entities ? { entities } : {}) }
  })
}

function dot(a: number[], b: number[]) {
  return a.reduce((total, value, index) => total + value * b[index], 0)
}

function encoderInput(model: Learner, state: number[], extra?: number[]) {
  return usesExpandedObservation(model) ? state.concat(extra ?? Array<number>(criticFeatures).fill(0)) : state
}

function featuresForState(model: Learner, state: number[], extra?: number[]) {
  const input = encoderInput(model, state, extra)
  return state.concat(model.encoder.map(row => Math.tanh(dot(input, row))))
}

function featuresForValue(model: Learner, context: number[], extra?: number[]) {
  if (!usesExpandedCritic(model)) return context
  return context.concat(extra ?? Array<number>(criticFeatures).fill(0))
}

export function placementFeatures(model: Learner, state: number[], extra?: number[]) {
  return featuresForValue(model, featuresForState(model, state, extra), extra)
}

export function placementEstimate(model: Learner, state: number[], extra?: number[]) {
  return 4.5 - 3.5 * Math.tanh(dot(placementFeatures(model, state, extra), model.critic))
}

type ActionRow = { index: number; detail: number[]; interactions: number[]; tokens: readonly number[]; entities: number[]; entityInteractions: number[]
  logit: number; probability: number; originalProbability?: number; kindMass?: number; conditional?: number }

function alternatives(model: Learner, context: number[], options: Option[], targetTemperature = 1): ActionRow[] {
  const counts = new Map<Kind, number>()
  for (const option of options) counts.set(option.kind, (counts.get(option.kind) ?? 0) + 1)
  // Every alternative of the same kind shares its state-dependent term.
  const kindLogits = new Map<Kind, number>()
  for (const [kind, count] of counts) {
    const index = kinds.indexOf(kind)
    if (index < 0) throw new Error("Invalid native action kind")
    kindLogits.set(kind, dot(context, model.actor[index]) - Math.log(count))
  }
  const rows = options.map(option => {
    const index = kinds.indexOf(option.kind)
    const detail = Array.from({ length: detailSize }, (_, i) => clamp(option.details?.[i] ?? 0))
    const interactions = detail.map((value, i) => value * context[stateSize + i])
    const actor = model.actor[index]
    const entities = actor.length === entityWidth
      ? Array.from({ length: entitySize }, (_, i) => clamp(option.entities?.[i] ?? 0)) : []
    const entityInteractions = entities.map((value, i) => value * context[stateSize + i])
    let logit = kindLogits.get(option.kind)! + (option.bias ?? 0)
    for (let i = 0; i < detailSize; i++) {
      logit += detail[i] * actor[contextSize + i]
      logit += interactions[i] * actor[contextSize + detailSize + i]
    }
    for (let i = 0; i < entities.length; i++) {
      logit += entities[i] * actor[width + i]
      logit += entityInteractions[i] * actor[width + entitySize + i]
    }
    const tokens = option.tokens ?? []
    logit += tokens.reduce((sum, token) => sum + model.identity[index][token], 0) / Math.max(1, tokens.length)
    if (!Number.isFinite(logit)) throw new Error("Invalid native action features")
    return { index, detail, interactions, entities, entityInteractions, tokens, logit }
  })
  const peak = Math.max(...rows.map(row => row.logit))
  const weights = rows.map(row => Math.exp(row.logit - peak))
  const total = weights.reduce((sum, weight) => sum + weight, 0)
  const distribution = rows.map((row, index) => ({ ...row, probability: weights[index] / total }))
  if (targetTemperature === 1) return distribution

  const groups = new Map<number, { mass: number; peak: number; denominator: number }>()
  for (const row of distribution) {
    const group = groups.get(row.index) ?? { mass: 0, peak: -Infinity, denominator: 0 }
    group.mass += row.probability
    group.peak = Math.max(group.peak, row.logit)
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
    return { ...row, originalProbability: row.probability, probability: group.mass * conditional,
      kindMass: group.mass, conditional }
  })
}

function logitDerivative(row: ActionRow, selected: boolean, selectedKind: number, targetTemperature: number) {
  if (row.conditional === undefined) return Number(selected) - row.probability
  const base = row.originalProbability!
  if (row.index !== selectedKind) return -base
  return base / row.kindMass! - base + (Number(selected) - row.conditional) / targetTemperature
}

function jointFeatures(context: number[], row: Pick<ActionRow, "detail" | "interactions" | "entities" | "entityInteractions">) {
  return context.concat(row.detail, row.interactions, row.entities, row.entityInteractions)
}

export function rankOptions(model: Learner, state: number[], options: Option[], extra?: number[]) {
  return alternatives(model, featuresForState(model, state, extra), options).map((row, index) => ({
    index, kind: options[index].kind, prior: row.probability
  })).sort((a, b) => b.prior - a.prior)
}

const steeringDeviation = 1

function steeringMean(model: Learner, features: number[]): Steering {
  return [dot(features, model.steering[0]), dot(features, model.steering[1])]
}

export function steeringFor(model: Learner, state: number[], options: Option[], index: number, extra?: number[]): Steering {
  const context = featuresForState(model, state, extra)
  return steeringMean(model, jointFeatures(context, alternatives(model, context, options)[index]))
}

function actionLogProbability(model: Learner, context: number[], row: ActionRow, steering?: Steering) {
  let logProbability = Math.log(Math.max(Number.MIN_VALUE, row.probability))
  if (steering) {
    const mean = steeringMean(model, jointFeatures(context, row))
    for (let i = 0; i < steering.length; i++) logProbability -= (steering[i] - mean[i]) ** 2 / (2 * steeringDeviation ** 2)
  }
  return logProbability
}

export function actorFor(model: Learner, random?: () => number, decisions?: Decision[], stage?: () => number,
  bestWithinKind = false, targetTemperature = 1, criticInput?: () => number[], kindTemperature = 1): PrepActor {
  if ((bestWithinKind || kindTemperature !== 1) && decisions) throw new Error("Alternative decoding is for evaluation only.")
  return (state, options) => {
    if (options.length === 1 && options[0].kind !== "steer") return { index: 0 }
    const extra = criticInput?.()
    const context = featuresForState(model, state, extra)
    const rows = alternatives(model, context, options, targetTemperature)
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
    if (bestWithinKind) {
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
    if (decisions) {
      decisions.push({ state, options, chosen, steering,
        ...(targetTemperature !== 1 ? { targetTemperature } : {}),
        ...(extra ? { criticInput: extra } : {}),
        stage: stage?.(), logProbability: actionLogProbability(model, context, rows[chosen], steering),
        value: Math.tanh(dot(featuresForValue(model, context, extra), model.critic)) })
    }
    return { index: chosen, steering }
  }
}

type PolicySample = {
  decision: Decision
  probabilities: number[]
  steering: (Steering | undefined)[]
}

function samplePolicy(model: Learner, episodes: Episode[]): PolicySample[] {
  const decisions = episodes.flatMap(episode => episode.decisions)
  const count = Math.min(512, decisions.length)
  return Array.from({ length: count }, (_, index) => {
    const decision = decisions[Math.floor((index + .5) * decisions.length / count)]
    const context = featuresForState(model, decision.state, decision.criticInput)
    const rows = alternatives(model, context, decision.options, decision.targetTemperature)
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
    const rows = alternatives(candidate, context, decision.options, decision.targetTemperature)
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

function constrainedUpdate(model: Learner, gradient: Learner, step: number, samples: PolicySample[], targetKl: number) {
  // Backtrack against the original rollout distribution across all optimizer epochs.
  for (let scale = 32; scale >= 1 / 32; scale /= 2) {
    const candidate = applyLearnerGradient(model, gradient, step * Math.min(1, scale), Math.max(1, scale))
    const policyKl = policyDivergence(candidate, samples)
    if (policyKl <= targetKl) return { model: candidate, policyKl, actorStepScale: scale }
  }
  return { model, policyKl: policyDivergence(model, samples), actorStepScale: 0 }
}

/** Terminal placement supplies the return. Optional round feedback adds a native PvP outcome target. */
export function reinforce(model: Learner, episodes: Episode[], rate = 0.18, epochs = 1, trace = 1, balancePhases = false, captureGradient = false, targetKl = 0, roundFeedback = 0, decisionTrace = 1, earlyTerminalThrough = 0) {
  const initialUpdate = model.updates
  if (targetKl && captureGradient) throw new Error("KL backtracking requires local rollout observations.")
  if (captureGradient && epochs !== 1) throw new Error("A gradient shard must use one synchronized update.")
  const training = episodes.map(episode => {
    const reward = (4.5 - episode.place) / 3.5
    const targets = Array<number>(episode.decisions.length).fill(reward)
    if (decisionTrace < 1) {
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
    let weights: number[] | undefined
    if (balancePhases) {
      const windows = episode.decisions.map(({ stage, state, strategy, draft }) => {
        if (stage === undefined) throw new Error("Phase balancing requires rollout stage numbers.")
        return stage + "/" + (draft ? "draft" : strategy === undefined ? state[16] : "strategy")
      })
      const totals = new Map<string, number>()
      for (const window of windows) totals.set(window, (totals.get(window) ?? 0) + 1)
      weights = windows.map(window => 1 / totals.get(window)!)
    }
    return { ...episode, reward, targets, weights }
  })
  const samples = targetKl ? samplePolicy(model, episodes) : undefined
  let result = policyUpdate(model, training, rate, epochs > 1, captureGradient, samples, targetKl)
  for (let epoch = 1; epoch < epochs; epoch++) result = policyUpdate(result.model, training, rate, true, false, samples, targetKl)
  return { ...result, model: { ...result.model, updates: initialUpdate + 1 } }
}

function emptyGradient(model?: Learner) {
  let gradient = network()
  if (model && usesExpandedCritic(model)) gradient = expandCritic(gradient)
  if (model && usesExpandedObservation(model)) gradient = expandPolicyObservation(gradient)
  if (model && usesEntityObservation(model)) gradient = expandEntityObservation(gradient)
  return gradient
}

function policyUpdate(model: Learner, episodes: (Episode & { reward: number; targets: number[]; weights?: number[] })[], rate: number, clipped: boolean, captureGradient = false, samples?: PolicySample[], targetKl = 0) {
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
        targetTemperature = 1, actorTarget } = decision
      const target = episode.targets[index]
      const sampleWeight = episode.weights?.[index] ?? 1
      effectiveDecisions += sampleWeight
      decisions++
      const context = featuresForState(model, state, decision.criticInput)
      const valueFeatures = featuresForValue(model, context, decision.criticInput)
      const value = Math.tanh(dot(valueFeatures, model.critic))
      const valueError = target - value
      baselineLoss += sampleWeight * valueError ** 2
      const criticWeight = actorTarget ? 0 : sampleWeight * valueError * (1 - value ** 2)
      const hiddenGradient = Array.from({ length: hiddenSize }, (_, i) => criticWeight * model.critic[stateSize + i])
      valueFeatures.forEach((feature, index) => { gradient.critic[index] += criticWeight * feature })
      const rows = alternatives(model, context, options, targetTemperature)
      let actorWeight = valueError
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
      rows.forEach((row, index) => {
        const weight = actorTarget ? sampleWeight * (actorTarget[index] - row.probability)
          : actorWeight * logitDerivative(row, index === chosen, rows[chosen].index, targetTemperature)
        kindWeights.set(row.index, (kindWeights.get(row.index) ?? 0) + weight)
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
      })
      for (const [kind, weight] of kindWeights) {
        context.forEach((feature, i) => { gradient.actor[kind][i] += weight * feature })
        for (let i = 0; i < hiddenSize; i++) hiddenGradient[i] += weight * model.actor[kind][stateSize + i]
      }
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
      const input = encoderInput(model, state, decision.criticInput)
      for (let i = 0; i < hiddenSize; i++) {
        const hiddenWeight = hiddenGradient[i] * (1 - context[stateSize + i] ** 2)
        input.forEach((feature, index) => { gradient.encoder[i][index] += hiddenWeight * feature })
      }
    }
  }
  if (decisions === 0) throw new Error("No native RL decisions in self-play")
  const step = rate / effectiveDecisions
  const update = samples?.length ? constrainedUpdate(model, gradient, step, samples, targetKl)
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
    add(total.critic, part.critic)
  }
  return total
}

export function applyLearnerGradient(model: Learner, gradient: Learner, step: number, actorScale = 1): Learner {
  const update = (weights: number[], gradients: number[], scale = 1) =>
    weights.map((weight, i) => clamp(weight + step * scale * gradients[i], -5, 5))
  const matrix = (weights: number[][], gradients: number[][], scale = 1) =>
    weights.map((row, i) => update(row, gradients[i], scale))
  return { version: 5, updates: model.updates + 1,
    encoder: matrix(model.encoder, gradient.encoder), actor: matrix(model.actor, gradient.actor, actorScale),
    critic: update(model.critic, gradient.critic), identity: matrix(model.identity, gradient.identity, actorScale),
    steering: matrix(model.steering, gradient.steering, actorScale) }
}
