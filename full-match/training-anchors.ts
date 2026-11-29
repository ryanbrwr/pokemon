import { readFileSync } from "node:fs"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Item, ItemRecipe, UnholdableItems } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import { PRECOMPUTED_POKEMONS_DATA } from "../.full-upstream/app/models/precomputed/precomputed-pokemon-data"
import { Rarity } from "../.full-upstream/app/types/enum/Game"
import { fight, fightSummary } from "../engine"
import { SynergyTiersThresholds } from "../.full-upstream/app/config"
import { computeSynergies } from "../.full-upstream/app/models/colyseus-models/synergies"
import type { Scenario, Side } from "../types"
import { boardKnown, boardValue } from "./board-model"

type RecordLineup = { elo: number; units: { name: string; items: string[] }[] }
export const anchorStages = [{ stage: 20, weight: 1 }, { stage: 24, weight: 2 }, { stage: 28, weight: 3 }]
export const anchorWeightTotal = anchorStages.reduce((total, entry) => total + entry.weight, 0)
const columns = [3, 4, 2, 5, 1, 6, 0, 7]

function key(record: RecordLineup) {
  return record.units.map(unit => unit.name + "/" + [...unit.items].sort().join(",")).sort().join(";")
}

export function loadTrainingAnchors(): Side[] {
  const records: RecordLineup[] = JSON.parse(readFileSync(
    process.env.PAC_TRAINING_ANCHORS ?? "full-match/benchmark/elite-coach-lineups.json", "utf8"))
  // The reserved training band is 1400-1449. A milestone readout may name another band explicitly.
  const [low, high] = (process.env.PAC_ANCHOR_BAND ?? "1400,1450").split(",").map(Number)
  const excluded = new Set(records.filter(record => record.elo >= 1450).map(key))
  const seen = new Set<string>()
  const result: Side[] = []
  for (const record of records) {
    if (record.elo < low || record.elo >= high || record.units.length < 5 || record.units.length > 10 ||
      record.units.some(unit => !Object.hasOwn(Pkm, unit.name) || unit.items.some(item => !Object.hasOwn(Item, item)))) continue
    const signature = key(record)
    if (excluded.has(signature) || seen.has(signature)) continue
    seen.add(signature)
    const ordered = record.units.map(unit => {
      const model = PokemonFactory.createPokemonFromName(unit.name as Pkm)
      return { ...unit, model }
    }).sort((a, b) => b.model.maxHP - a.model.maxHP)
    const count = [0, 0, 0, 0]
    const units = ordered.map(({ name, items, model }, index) => {
      const row = model.range <= 1 ? 3 : 1
      const offset = count[row]++
      return { id: String(index), name, items, stars: model.stars,
        x: columns[offset % columns.length], y: offset < columns.length ? row : 2 }
    })
    result.push({ name: "Training anchor " + (result.length + 1), elo: record.elo, units, items: [], level: units.length })
  }
  if (result.length < 2) throw new Error("Need two distinct lineups in the requested band")
  return result
}

export function scoreAgainstTrainingAnchors(anchors: Side[], player: Side, stage: number, seed: number, rule: string | null) {
  const offset = (Math.imul(seed, 17) + stage * 31) >>> 0
  const start = offset % anchors.length
  const stride = 1 + (offset >>> 8) % (anchors.length - 1)
  let score = 0
  for (const [index, opponent] of [anchors[start], anchors[(start + stride) % anchors.length]].entries()) {
    const scenario: Scenario = { id: "training-anchor", label: "", stage, hp: 100, gold: 0,
      shop: [], xp: 0, freeRolls: 0, additions: [], player, opponent, original: "", weather: "", rule, playerWasRed: false }
    const outcome = fight(scenario, player, opponent, seed ^ (stage * 797 + index * 1337), index === 1)
    const survivors = Math.min(1, outcome.remaining[1] / opponent.units.length)
    score += outcome.outcome === "win" ? 1 : outcome.outcome === "draw" ? 0.5 : (1 - survivors) * 0.4
  }
  return score / 2
}

/**
 * Which part of a 1400-1449 lineup beats this board? Each variant swaps one ingredient
 * and replays the same fights on the same seeds.
 */
export function ablateAgainstAnchors(anchors: Side[], player: Side, stage: number, seed: number, rule: string | null) {
  const fielded = (side: Side) => side.units.filter(unit => unit.y > 0)
  // Rebuild units from name and stars so swapped items are applied to clean stats.
  const rebuilt = (side: Side): Side => ({ ...side, units: side.units.map(({ id, name, x, y, stars, items }) => ({ id, name, x, y, stars, items })) })
  const stripped = (side: Side): Side => ({ ...side, units: side.units.map(unit => ({ ...unit, items: [] })) })
  const withItemsFrom = (target: Side, donor: Side): Side => {
    // The most itemized unit receives the donor's most itemized set, and so on down.
    const sets = fielded(donor).map(unit => unit.items).sort((a, b) => b.length - a.length)
    const order = fielded(target).slice().sort((a, b) => b.items.length - a.items.length)
    const assigned = new Map(order.map((unit, index) => [unit.id, sets[index] ?? []]))
    return { ...target, units: target.units.map(unit => assigned.has(unit.id) ? { ...unit, items: [...assigned.get(unit.id)!] } : unit) }
  }
  const capped = (side: Side, count: number): Side => ({ ...side, units: side.units.slice(0, count), level: Math.min(count, side.units.length) })
  const clean = rebuilt(player)
  // Every unit taken to the end of its evolution line: what the same roster would be with unlimited upgrades.
  const evolved = (side: Side): Side => ({ ...side, units: side.units.map(unit => {
    if (unit.y === 0) return unit
    let name = unit.name as Pkm
    let stars = unit.stars
    for (let step = 0; step < 3; step++) {
      const model = PokemonFactory.createPokemonFromName(name)
      stars = model.stars
      if (!model.evolution || model.evolution === Pkm.DEFAULT) break
      name = model.evolution
    }
    return { ...unit, name, stars: PokemonFactory.createPokemonFromName(name).stars ?? stars }
  }) })
  const variants: Record<string, (anchor: Side) => [Side, Side]> = {
    asPlayed: anchor => [player, anchor],
    rebuiltBaseline: anchor => [clean, anchor],
    humanBoardWithoutItems: anchor => [player, stripped(anchor)],
    bothWithoutItems: anchor => [stripped(clean), stripped(anchor)],
    craftUnitsWithHumanItems: anchor => [withItemsFrom(clean, anchor), anchor],
    humanUnitsWithCraftItems: anchor => [player, withItemsFrom(anchor, player)],
    humanBoardCappedToCraftSize: anchor => [player, capped(anchor, fielded(player).length)],
    craftFullyEvolved: anchor => [evolved(clean), anchor],
    craftFullyEvolvedBothWithoutItems: anchor => [stripped(evolved(clean)), stripped(anchor)],
  }
  const offset = (Math.imul(seed, 17) + stage * 31) >>> 0
  const picks = [0, 1, 2].map(index => anchors[(offset + index * (1 + (offset >>> 8) % (anchors.length - 1))) % anchors.length])
  return Object.entries(variants).map(([variant, build]) => {
    let score = 0, wins = 0, fights = 0
    for (const [index, anchor] of picks.entries()) {
      try {
        const [mine, theirs] = build(anchor)
        const scenario: Scenario = { id: "anchor-ablation", label: "", stage, hp: 100, gold: 0,
          shop: [], xp: 0, freeRolls: 0, additions: [], player: mine, opponent: theirs, original: "", weather: "", rule, playerWasRed: false }
        const outcome = fight(scenario, mine, theirs, seed ^ (stage * 797 + index * 1337), index === 1)
        const survivors = Math.min(1, outcome.remaining[1] / Math.max(1, theirs.units.length))
        score += outcome.outcome === "win" ? 1 : outcome.outcome === "draw" ? 0.5 : (1 - survivors) * 0.4
        wins += Number(outcome.outcome === "win")
        fights++
      } catch { /* A variant the engine cannot build is left out of this board's average. */ }
    }
    return { variant, score: fights ? score / fights : 0, wins, fights }
  })
}

/** Unit quality of a fielded lineup: stars, rarity, finished evolution lines and trait tiers. */
export function profileLineup(units: { name: string; items: string[] }[]) {
  const stars = [0, 0, 0, 0]
  const rarity: Record<string, number> = {}
  let finished = 0
  const models = units.map(unit => {
    const model = PokemonFactory.createPokemonFromName(unit.name as Pkm)
    stars[Math.min(3, Math.max(1, model.stars)) - 1]++
    rarity[model.rarity] = (rarity[model.rarity] ?? 0) + 1
    finished += Number(!model.hasEvolution)
    model.positionY = 1
    for (const item of unit.items) model.items.add(item as Item)
    return model
  })
  let tiers = 0, deepTraits = 0
  try {
    for (const [trait, count] of computeSynergies(models as never)) {
      const depth = (SynergyTiersThresholds[trait] ?? []).filter(step => step <= count).length
      tiers += depth
      deepTraits += Number(depth >= 3)
    }
  } catch { /* Trait depth is reported as zero when the lineup cannot be rebuilt. */ }
  return { units: units.length, oneStar: stars[0], twoStar: stars[1], threeStar: stars[2], finished, tiers, deepTraits, rarity }
}

export function profileAnchors(anchors: Side[]) {
  return anchors.map(anchor => profileLineup(anchor.units))
}

/**
 * A ruler with a middle: the same lineups carrying none, a third, two thirds or all of their items.
 * A board's level is the item share at which it breaks even.
 */
export const gradedShares = [0, 1 / 3, 2 / 3, 1]
export function gradedAnchorScores(anchors: Side[], player: Side, stage: number, seed: number, rule: string | null) {
  const offset = (Math.imul(seed, 17) + stage * 31) >>> 0
  const picks = [0, 1, 2].map(index => anchors[(offset + index * (1 + (offset >>> 8) % (anchors.length - 1))) % anchors.length])
  return gradedShares.map(share => {
    let score = 0, wins = 0, fights = 0
    for (const [index, anchor] of picks.entries()) {
      const theirs: Side = { ...anchor, units: anchor.units.map(unit => ({ ...unit, items: unit.items.slice(0, Math.round(unit.items.length * share)) })) }
      try {
        const scenario: Scenario = { id: "graded-anchor", label: "", stage, hp: 100, gold: 0,
          shop: [], xp: 0, freeRolls: 0, additions: [], player, opponent: theirs, original: "", weather: "", rule, playerWasRed: false }
        const outcome = fight(scenario, player, theirs, seed ^ (stage * 797 + index * 1337), index === 1)
        const survivors = Math.min(1, outcome.remaining[1] / Math.max(1, theirs.units.length))
        score += outcome.outcome === "win" ? 1 : outcome.outcome === "draw" ? 0.5 : (1 - survivors) * 0.4
        wins += Number(outcome.outcome === "win")
        fights++
      } catch { /* Left out of this board's average. */ }
    }
    return { score: fights ? score / fights : 0, wins, fights }
  })
}

type PlacedRecord = RecordLineup & { place?: number; placement?: number }
export type PlacedLineup = { side: Side; place: number }

/** Human final boards with the place their owner finished, for like-for-like comparison with a policy's own final boards. */
export function loadPlacedLineups(): PlacedLineup[] {
  const records: PlacedRecord[] = JSON.parse(readFileSync(
    process.env.PAC_TRAINING_ANCHORS ?? "full-match/benchmark/elite-coach-lineups.json", "utf8"))
  const [low, high] = (process.env.PAC_ANCHOR_BAND ?? "1400,1450").split(",").map(Number)
  const result: PlacedLineup[] = []
  for (const record of records) {
    const place = record.place ?? record.placement
    if (!place || record.elo < low || record.elo >= high || record.units.length < 5 || record.units.length > 10 ||
      record.units.some(unit => !Object.hasOwn(Pkm, unit.name) || unit.items.some(item => !Object.hasOwn(Item, item)))) continue
    const ordered = record.units.map(unit => ({ ...unit, model: PokemonFactory.createPokemonFromName(unit.name as Pkm) }))
      .sort((a, b) => b.model.maxHP - a.model.maxHP)
    const count = [0, 0, 0, 0]
    const units = ordered.map(({ name, items, model }, index) => {
      const row = model.range <= 1 ? 3 : 1
      const offset = count[row]++
      return { id: String(index), name, items, stars: model.stars, x: columns[offset % columns.length], y: offset < columns.length ? row : 2 }
    })
    result.push({ place, side: { name: "Placed lineup " + (result.length + 1), elo: record.elo, units, items: [], level: units.length } })
  }
  return result
}

export const placeBracket = (place: number) => place === 1 ? "first" : place <= 4 ? "second-to-fourth" : "fifth-to-eighth"

/** Fight a final board against human final boards from the same finishing bracket. */
export function bracketScores(lineups: PlacedLineup[], player: Side, place: number, stage: number, seed: number, rule: string | null) {
  const bracket = placeBracket(place)
  const pool = lineups.filter(lineup => placeBracket(lineup.place) === bracket)
  const result = { bracket, fights: 0, wins: 0, winsWithoutItems: 0 }
  if (!pool.length) return result
  const start = (Math.imul(seed, 17) + place * 31) >>> 0
  for (let index = 0; index < Math.min(4, pool.length); index++) {
    const anchor = pool[(start + index) % pool.length].side
    const bare: Side = { ...anchor, units: anchor.units.map(unit => ({ ...unit, items: [] })) }
    try {
      const scenario = (opponent: Side): Scenario => ({ id: "final-bracket", label: "", stage, hp: 100, gold: 0,
        shop: [], xp: 0, freeRolls: 0, additions: [], player, opponent, original: "", weather: "", rule, playerWasRed: false })
      const full = fight(scenario(anchor), player, anchor, seed ^ (stage * 797 + index * 1337), index % 2 === 1)
      const none = fight(scenario(bare), player, bare, seed ^ (stage * 797 + index * 1337), index % 2 === 1)
      result.fights++
      result.wins += Number(full.outcome === "win")
      result.winsWithoutItems += Number(none.outcome === "win")
    } catch { /* Left out. */ }
  }
  return result
}

type StageRecord = { stage: number; elo: number; life: number; units: { name: string; items: string[]; x: number; y: number; stars: number }[] }

/** Real ranked boards by stage, extracted from replay files with their true positions. */
export function loadStageLineups(): Map<number, Side[]> {
  const records: StageRecord[] = JSON.parse(readFileSync(process.env.PAC_STAGE_LINEUPS!, "utf8"))
  const stages = new Map<number, Side[]>()
  for (const record of records) {
    if (record.units.some(unit => !Object.hasOwn(Pkm, unit.name) || unit.items.some(item => !Object.hasOwn(Item, item)))) continue
    const units = record.units.map((unit, index) => ({ id: String(index), ...unit }))
    const list = stages.get(record.stage) ?? []
    list.push({ name: "Replay board", elo: record.elo, units, items: [], level: units.length })
    stages.set(record.stage, list)
  }
  return stages
}

export function stageScores(stages: Map<number, Side[]>, player: Side, stage: number, seed: number, rule: string | null) {
  const pool = stages.get(stage) ?? []
  const result = { fights: 0, wins: 0, draws: 0 }
  const start = (Math.imul(seed, 17) + stage * 31) >>> 0
  for (let index = 0; index < Math.min(4, pool.length); index++) {
    const opponent = pool[(start + index * 5) % pool.length]
    try {
      const scenario: Scenario = { id: "stage-lineup", label: "", stage, hp: 100, gold: 0,
        shop: [], xp: 0, freeRolls: 0, additions: [], player, opponent, original: "", weather: "", rule, playerWasRed: false }
      const outcome = fight(scenario, player, opponent, seed ^ (stage * 797 + index * 1337), index % 2 === 1)
      result.fights++
      result.wins += Number(outcome.outcome === "win")
      result.draws += Number(outcome.outcome === "draw")
    } catch { /* Left out. */ }
  }
  return result
}

/**
 * Item study against real boards from the same stage. Is the gap which items, who holds them, or the units?
 * Selection fights and evaluation fights use different opponents, so a searched assignment is scored honestly.
 */
export function itemStudy(stages: Map<number, Side[]>, player: Side, stage: number, seed: number, rule: string | null) {
  const pool = stages.get(stage) ?? []
  if (pool.length < 8) return
  const start = (Math.imul(seed, 17) + stage * 31) >>> 0
  const pick = (index: number) => pool[(start + index * 5) % pool.length]
  const evaluation = [0, 1, 2, 3].map(pick)
  const selection = [4, 5].map(pick)
  const donor = pick(6)
  const draw = (() => { let state = (seed ^ (stage * 2654435761)) >>> 0; return () => ((state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 4294967296) })()
  const fielded = (side: Side) => side.units.filter(unit => unit.y > 0)
  const clean: Side = { ...player, units: player.units.map(({ id, name, x, y, stars, items }) => ({ id, name, x, y, stars, items })) }
  const stripped = (side: Side): Side => ({ ...side, units: side.units.map(unit => ({ ...unit, items: [] })) })
  const dealt = (side: Side, sets: string[][]): Side => {
    const order = fielded(side)
    const assigned = new Map(order.map((unit, index) => [unit.id, sets[index] ?? []]))
    return { ...side, units: side.units.map(unit => assigned.has(unit.id) ? { ...unit, items: assigned.get(unit.id)! } : unit) }
  }
  const mine = fielded(clean).flatMap(unit => unit.items)
  const shuffled = () => {
    const sets: string[][] = fielded(clean).map(() => [])
    for (const item of mine.slice().sort(() => draw() - .5)) {
      const open = sets.filter(set => set.length < 3 && !set.includes(item))
      if (open.length) open[Math.floor(draw() * open.length)].push(item)
    }
    return dealt(clean, sets)
  }
  const stacked = (rank: (unit: Side["units"][number]) => number) => {
    // Fill three slots on the best-ranked unit before moving to the next.
    const order = fielded(clean).slice().sort((a, b) => rank(b) - rank(a))
    const sets = new Map(order.map(unit => [unit.id, [] as string[]]))
    for (const item of mine) {
      const holder = order.find(unit => sets.get(unit.id)!.length < 3 && !sets.get(unit.id)!.includes(item))
      if (holder) sets.get(holder.id)!.push(item)
    }
    return { ...clean, units: clean.units.map(unit => sets.has(unit.id) ? { ...unit, items: sets.get(unit.id)! } : unit) }
  }
  const statsOf = new Map(player.units.map(unit => [unit.id, unit.stats ?? {}]))
  const play = (side: Side, opponents: Side[], opponentItems = true) => {
    let wins = 0, fights = 0
    for (const [index, opponent] of opponents.entries()) {
      const theirs = opponentItems ? opponent : stripped(opponent)
      try {
        const scenario: Scenario = { id: "item-study", label: "", stage, hp: 100, gold: 0,
          shop: [], xp: 0, freeRolls: 0, additions: [], player: side, opponent: theirs, original: "", weather: "", rule, playerWasRed: false }
        wins += Number(fight(scenario, side, theirs, seed ^ (stage * 797 + index * 1337), index % 2 === 1).outcome === "win")
        fights++
      } catch { /* Left out. */ }
    }
    return { wins, fights }
  }
  const candidates = [clean, ...Array.from({ length: 8 }, shuffled),
    stacked(unit => (statsOf.get(unit.id)?.atk ?? 0) * Math.max(1, statsOf.get(unit.id)?.range ?? 1)),
    stacked(unit => statsOf.get(unit.id)?.maxHP ?? 0), stacked(unit => unit.stars ?? 1)]
  const searched = candidates.map(candidate => ({ candidate, wins: play(candidate, selection).wins }))
    .sort((a, b) => b.wins - a.wins)[0].candidate
  const donorSets = fielded(donor).map(unit => [...unit.items]).sort((a, b) => b.length - a.length)
  const byItems = fielded(clean).slice().sort((a, b) => b.items.length - a.items.length)
  const withDonor: Side = { ...clean, units: clean.units.map(unit => {
    const rank = byItems.indexOf(unit)
    return rank >= 0 ? { ...unit, items: donorSets[rank] ?? [] } : unit
  }) }
  return {
    asPlayed: play(player, evaluation),
    rebuilt: play(clean, evaluation),
    bothWithoutItems: play(stripped(clean), evaluation, false),
    humanWithoutItems: play(clean, evaluation, false),
    craftWithoutItems: play(stripped(clean), evaluation),
    shuffledPlacement: play(shuffled(), evaluation),
    stackedOnAttacker: play(candidates[9], evaluation),
    stackedOnTank: play(candidates[10], evaluation),
    searchedPlacement: play(searched, evaluation),
    humanItemSet: play(withDonor, evaluation),
    census: fielded(clean).map(unit => [unit.name, unit.items] as const),
  }
}

const craftedItems = Object.entries(ItemRecipe).flatMap(([name, parts]) =>
  parts?.length === 2 && !(UnholdableItems as readonly string[]).includes(name) ? [name] : [])

/**
 * Measured item effects: add one finished item to one unit on a real board and replay the same fights.
 * Each row is the change that single item caused, with the features of the unit that received it.
 */
export function itemEffects(stages: Map<number, Side[]>, player: Side, stage: number, seed: number, rule: string | null, samples = 16) {
  const pool = stages.get(stage) ?? []
  if (pool.length < 8) return
  const start = (Math.imul(seed, 17) + stage * 31) >>> 0
  const opponents = [0, 1, 2, 3].map(index => pool[(start + index * 5) % pool.length])
  let state = (seed ^ Math.imul(stage, 2654435761)) >>> 0
  const draw = () => ((state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 4294967296)
  const clean: Side = { ...player, units: player.units.map(({ id, name, x, y, stars, items }) => ({ id, name, x, y, stars, items })) }
  const statsOf = new Map(player.units.map(unit => [unit.id, unit.stats ?? {}]))
  const fielded = clean.units.filter(unit => unit.y > 0)
  const open = fielded.filter(unit => unit.items.length < 3)
  if (!open.length) return
  const rankBy = (key: string) => {
    const order = fielded.slice().sort((a, b) => (statsOf.get(b.id)?.[key] ?? 0) - (statsOf.get(a.id)?.[key] ?? 0))
    return new Map(order.map((unit, index) => [unit.id, index]))
  }
  const sturdiness = rankBy("maxHP"), attack = rankBy("atk")
  const play = (side: Side) => {
    const swings: number[] = []
    let wins = 0
    for (const [index, opponent] of opponents.entries()) {
      const scenario: Scenario = { id: "item-effect", label: "", stage, hp: 100, gold: 0,
        shop: [], xp: 0, freeRolls: 0, additions: [], player: side, opponent, original: "", weather: "", rule, playerWasRed: false }
      const outcome = fightSummary(scenario, side, opponent, seed ^ (stage * 797 + index * 1337), index % 2 === 1)
      swings.push(outcome.hpSwing)
      wins += Number(outcome.outcome === "win")
    }
    return { wins, swing: swings.reduce((sum, swing) => sum + swing, 0) / swings.length }
  }
  let base: ReturnType<typeof play>
  try { base = play(clean) } catch { return }
  const rows: (string | number)[][] = []
  for (let sample = 0; sample < samples; sample++) {
    const unit = open[Math.floor(draw() * open.length)]
    const item = craftedItems[Math.floor(draw() * craftedItems.length)]
    if (unit.items.includes(item)) continue
    try {
      const after = play({ ...clean, units: clean.units.map(other => other === unit ? { ...other, items: [...other.items, item] } : other) })
      const stats = statsOf.get(unit.id) ?? {}
      rows.push([item, unit.name, unit.stars ?? 1, Number((stats.range ?? 1) > 1), Math.round(stats.maxHP ?? 0), Math.round(stats.atk ?? 0),
        Math.round(stats.maxPP ?? 0), unit.items.length, sturdiness.get(unit.id) ?? 9, attack.get(unit.id) ?? 9, unit.y,
        after.wins - base.wins, Math.round((after.swing - base.swing) * 10) / 10])
    } catch { /* An item the engine cannot apply to this unit is skipped. */ }
  }
  return { baseWins: base.wins, baseSwing: Math.round(base.swing * 10) / 10, units: fielded.length, rows }
}

const fieldable = new Set<string>([Rarity.COMMON, Rarity.UNCOMMON, Rarity.RARE, Rarity.EPIC, Rarity.ULTRA, Rarity.UNIQUE, Rarity.LEGENDARY])
const unitCatalog = Object.entries(PRECOMPUTED_POKEMONS_DATA).flatMap(([name, data]) =>
  data && fieldable.has(data.rarity) && !data.additional && !data.regional &&
    (data.stars >= 2 || data.rarity === Rarity.UNIQUE || data.rarity === Rarity.LEGENDARY)
    ? [{ name, stars: data.stars, rarity: data.rarity as string, range: data.range }] : [])

/**
 * Measured unit effects: replace one fielded unit with a candidate, keep its items, and replay the same fights.
 * Each row is what that one substitution caused, with the trait depth before and after.
 */
export function unitEffects(stages: Map<number, Side[]>, player: Side, stage: number, seed: number, rule: string | null, samples = 16) {
  const pool = stages.get(stage) ?? []
  if (pool.length < 8) return
  const start = (Math.imul(seed, 17) + stage * 31) >>> 0
  const opponents = [0, 1, 2, 3].map(index => pool[(start + index * 5) % pool.length])
  let state = (seed ^ Math.imul(stage, 40503)) >>> 0
  const draw = () => ((state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 4294967296)
  const clean: Side = { ...player, units: player.units.map(({ id, name, x, y, stars, items }) => ({ id, name, x, y, stars, items })) }
  const fielded = clean.units.filter(unit => unit.y > 0)
  if (fielded.length < 3) return
  const health = new Map(player.units.map(unit => [unit.id, unit.stats?.maxHP ?? 0]))
  const sturdiness = new Map(fielded.slice().sort((a, b) => (health.get(b.id) ?? 0) - (health.get(a.id) ?? 0)).map((unit, index) => [unit.id, index]))
  const play = (side: Side) => {
    let wins = 0, swing = 0
    for (const [index, opponent] of opponents.entries()) {
      const scenario: Scenario = { id: "unit-effect", label: "", stage, hp: 100, gold: 0,
        shop: [], xp: 0, freeRolls: 0, additions: [], player: side, opponent, original: "", weather: "", rule, playerWasRed: false }
      const outcome = fightSummary(scenario, side, opponent, seed ^ (stage * 797 + index * 1337), index % 2 === 1)
      wins += Number(outcome.outcome === "win")
      swing += outcome.hpSwing / opponents.length
    }
    return { wins, swing }
  }
  let base: ReturnType<typeof play>
  let before: ReturnType<typeof profileLineup>
  try { base = play(clean); before = profileLineup(fielded) } catch { return }
  const rows: (string | number)[][] = []
  for (let sample = 0; sample < samples; sample++) {
    const outgoing = fielded[Math.floor(draw() * fielded.length)]
    const candidate = unitCatalog[Math.floor(draw() * unitCatalog.length)]
    if (candidate.name === outgoing.name || fielded.some(unit => unit.name === candidate.name)) continue
    const old = PRECOMPUTED_POKEMONS_DATA[outgoing.name as Pkm]
    // Melee units fight from the front row and ranged units from the back, in a free column if the row changes.
    const row = candidate.range <= 1 ? 3 : 1
    const taken = new Set(fielded.filter(unit => unit !== outgoing && unit.y === row).map(unit => unit.x))
    const column = outgoing.y === row ? outgoing.x : [3, 4, 2, 5, 1, 6, 0, 7].find(x => !taken.has(x))
    if (column === undefined) continue
    const incoming = { ...outgoing, name: candidate.name, stars: candidate.stars, x: column, y: row }
    const next = fielded.map(unit => unit === outgoing ? incoming : unit)
    try {
      const after = play({ ...clean, units: clean.units.map(unit => unit === outgoing ? incoming : unit) })
      const profile = profileLineup(next)
      rows.push([candidate.name, candidate.stars, candidate.rarity, outgoing.name, outgoing.stars ?? 1, old?.rarity ?? "", sturdiness.get(outgoing.id) ?? 9,
        outgoing.items.length, after.wins - base.wins, Math.round((after.swing - base.swing) * 10) / 10,
        before.tiers, profile.tiers, before.deepTraits, profile.deepTraits])
    } catch { /* A unit the engine cannot field here is skipped. */ }
  }
  return { baseWins: base.wins, units: fielded.length, rows }
}

const contextCatalog = Object.entries(PRECOMPUTED_POKEMONS_DATA).flatMap(([name, data]) =>
  data && fieldable.has(data.rarity) && !data.additional && !data.regional
    ? [{ name, stars: data.stars, range: data.range }] : [])
type ContextEdit = ["u", number, string, number, number, number] | ["i", number, string] | ["s", number, string, number, number, number, ...string[]]

/**
 * Board-context measurements: the whole fielded board is recorded with every edit, so a model can learn what an edit is
 * worth on this board rather than on average. Edits are one unit substitution or one added item, alone and in pairs
 * (each pair is played as A, B and A+B, which measures how far effects are from adding up). Every board plays the same
 * four real boards with the same seeds; the result is reported as two halves so the noise in a label can be measured.
 */
export function contextEffects(stages: Map<number, Side[]>, player: Side, stage: number, seed: number, rule: string | null, singles = 4, pairs = 4, swaps = 8) {
  const pool = stages.get(stage) ?? []
  if (pool.length < 8) return
  const start = (Math.imul(seed, 17) + stage * 31) >>> 0
  const opponents = [0, 1, 2, 3].map(index => pool[(start + index * 5) % pool.length])
  let state = (seed ^ Math.imul(stage, 69069)) >>> 0
  const draw = () => ((state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 4294967296)
  const fielded = player.units.filter(unit => unit.y > 0).map(({ id, name, x, y, stars, items }) => ({ id, name, x, y, stars: stars ?? 1, items }))
  if (fielded.length < 3) return
  const play = (units: typeof fielded) => {
    const side: Side = { ...player, units }
    const halves = [0, 0]
    let wins = 0
    for (const [index, opponent] of opponents.entries()) {
      const scenario: Scenario = { id: "context-effect", label: "", stage, hp: 100, gold: 0,
        shop: [], xp: 0, freeRolls: 0, additions: [], player: side, opponent, original: "", weather: "", rule, playerWasRed: false }
      const outcome = fightSummary(scenario, side, opponent, seed ^ (stage * 797 + index * 1337), index % 2 === 1)
      halves[index >> 1] += outcome.hpSwing / 2
      wins += Number(outcome.outcome === "win")
    }
    return [halves[0], halves[1], wins]
  }
  const propose = (): ContextEdit | undefined => {
    const index = Math.floor(draw() * fielded.length), unit = fielded[index]
    if (draw() < 0.5) {
      const item = craftedItems[Math.floor(draw() * craftedItems.length)]
      return unit.items.length < 3 && !unit.items.includes(item) ? ["i", index, item] : undefined
    }
    const candidate = contextCatalog[Math.floor(draw() * contextCatalog.length)]
    if (fielded.some(other => other.name === candidate.name)) return
    const row = candidate.range <= 1 ? 3 : 1
    const taken = new Set(fielded.filter(other => other !== unit && other.y === row).map(other => other.x))
    const column = unit.y === row ? unit.x : [3, 4, 2, 5, 1, 6, 0, 7].find(x => !taken.has(x))
    return column === undefined ? undefined : ["u", index, candidate.name, candidate.stars, column, row]
  }
  const apply = (units: typeof fielded, edit: ContextEdit) => units.map((unit, index) => index !== edit[1] ? unit
    : edit[0] === "i" ? { ...unit, items: [...unit.items, edit[2]] }
    : edit[0] === "s" ? { ...unit, name: edit[2], stars: edit[3], x: edit[4], y: edit[5], items: edit.slice(6) as string[] }
    : { ...unit, name: edit[2], stars: edit[3], x: edit[4], y: edit[5] })
  // A swap the player could really make: a benched unit comes in with its own items and a fielded unit leaves with its items.
  const bench = player.units.filter(unit => unit.y === 0 && PRECOMPUTED_POKEMONS_DATA[unit.name as Pkm] && !fielded.some(other => other.name === unit.name))
  const proposeSwap = (): ContextEdit | undefined => {
    if (!bench.length) return
    const incoming = bench[Math.floor(draw() * bench.length)]
    const index = Math.floor(draw() * fielded.length), unit = fielded[index]
    const row = (PRECOMPUTED_POKEMONS_DATA[incoming.name as Pkm]?.range ?? 1) <= 1 ? 3 : 1
    const taken = new Set(fielded.filter(other => other !== unit && other.y === row).map(other => other.x))
    const column = unit.y === row ? unit.x : [3, 4, 2, 5, 1, 6, 0, 7].find(x => !taken.has(x))
    return column === undefined ? undefined : ["s", index, incoming.name, incoming.stars ?? 1, column, row, ...incoming.items]
  }
  const legal = (units: typeof fielded) => new Set(units.map(unit => unit.x * 8 + unit.y)).size === units.length &&
    new Set(units.map(unit => unit.name)).size === units.length
  let base: number[]
  try { base = play(fielded) } catch { return }
  const delta = (units: typeof fielded) => play(units).map((value, index) => Math.round((value - base[index]) * 10) / 10)
  const rows: unknown[] = []
  for (let sample = 0; sample < singles + pairs; sample++) {
    const first = propose(), second = sample < pairs ? propose() : undefined
    if (!first) continue
    try {
      const one = apply(fielded, first)
      if (!legal(one)) continue
      if (!second || second[1] === first[1]) { rows.push([[first], delta(one)]); continue }
      const two = apply(fielded, second), both = apply(one, second)
      if (!legal(two) || !legal(both)) continue
      rows.push([[first, second], delta(one), delta(two), delta(both)])
    } catch { /* An edit the engine cannot field is skipped. */ }
  }
  const tried = new Set<string>()
  for (let sample = 0; sample < swaps; sample++) {
    const swap = proposeSwap()
    if (!swap || tried.has(swap[1] + swap[2])) continue
    tried.add(swap[1] + swap[2])
    try {
      const next = apply(fielded, swap)
      if (legal(next)) rows.push([[swap], delta(next)])
    } catch { /* A swap the engine cannot field is skipped. */ }
  }
  return { board: fielded.map(unit => [unit.name, unit.stars, unit.x, unit.y, ...unit.items]), base: base.map(value => Math.round(value * 10) / 10), rows,
    // The simulator's own evaluation of the fitted board model, to check it against the fitting code.
    ...(boardKnown(fielded) ? { value: Math.round(boardValue(fielded, stage) * 1000) / 1000 } : {}) }
}
