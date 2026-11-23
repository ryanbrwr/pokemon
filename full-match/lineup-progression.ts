import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { Rarity } from "../.full-upstream/app/types/enum/Game"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm, PkmFamily } from "../.full-upstream/app/types/enum/Pokemon"

type Offer = { unit: Pokemon; cost: number }
type Route = { offer: Pokemon; count: number; cost: number; now: Pokemon; future: Pokemon; remaining: number }
type Options = {
  lineup: Pokemon[]
  owned: Pokemon[]
  offers: Offer[]
  slots: number
  nextSlots?: number
  cash: number
  reserve: number
  hp: number
  stage: number
  levelCost?: number
  nextLevelCost?: number
  nextIncome: number
  copy: (name: Pkm) => Pokemon | null
  score: (team: Pokemon[]) => number
}
const family = (unit: Pokemon) => PkmFamily[unit.name] ?? unit.name
const usable = (unit: Pokemon) => unit.canBePlaced && unit.doesCountForTeamSize

/** Search visible investment packages through the next usable slot and evolution. */
export function lineupProgression(options: Options) {
  const { lineup, owned, offers, slots, nextSlots, stage, hp, score } = options
  if (stage < 8 || hp <= Math.ceil(stage / 2) + 12 || lineup.length < 4) return
  const bench = owned.filter(unit => unit.positionY === 0 && !lineup.includes(unit) && usable(unit))
  const groups = new Map<Pkm, Pokemon[]>()
  for (const unit of owned) {
    if (unit.items.has(Item.EVIOLITE)) continue
    const group = groups.get(unit.name)
    if (group) group.push(unit)
    else groups.set(unit.name, [unit])
  }
  function forecast(unit: Pokemon, stock: Pokemon[]) {
    if (unit.evolutionRule.type !== EvolutionRuleType.COUNT || unit.evolution === Pkm.DEFAULT) return
    const evolution = options.copy(unit.evolution)
    if (!evolution) return
    const holder = stock.find(other => other.positionY > 0 && other.items.size)
    if (holder) for (const item of holder.items) evolution.items.add(item)
    return { unit: evolution, required: unit.evolutionRule.numberRequired }
  }
  const projectedSlots = nextSlots ?? slots
  let next = lineup
  const currentScore = score(lineup)
  let nextScore = currentScore
  if (lineup.length < projectedSlots) {
    const fieldFamilies = new Set(lineup.map(family))
    for (const unit of bench) {
      if (fieldFamilies.has(family(unit))) continue
      const candidate = [...lineup, unit]
      const candidateScore = score(candidate)
      if (candidateScore > nextScore) {
        next = candidate
        nextScore = candidateScore
      }
    }
  }
  const routes: Route[] = []
  const optionsByName = new Map<Pkm, Offer[]>()
  for (const offer of offers) {
    if (!usable(offer.unit)) continue
    const previous = optionsByName.get(offer.unit.name)
    if (previous) previous.push(offer)
    else optionsByName.set(offer.unit.name, [offer])
  }
  const maxSpend = Math.max(0, options.cash - options.reserve)
  for (const [{ unit, cost }, ...copies] of optionsByName.values()) {
    if (cost > maxSpend) continue
    const stock = groups.get(unit.name) ?? []
    const evolved = forecast(unit, stock)
    const evolution = evolved?.unit
    const missing = Math.max(1, (evolved?.required ?? 1) - stock.length)
    const available = Math.min(1 + copies.length, missing)
    // A long shot with no existing copy has little claim on the bench. Score
    // its immediately playable form, and discount the possible evolution.
    for (const count of [...new Set([1, available])]) {
      if (cost * count > maxSpend) continue
      const future = evolution ?? unit
      const remaining = Math.max(0, missing - count)
      routes.push({ offer: unit, cost: cost * count, count, now: evolution && remaining === 0 ? evolution : unit,
        future, remaining })
    }
  }

  function gain(base: Pokemon[], baseline: number, capacity: number, entering: Pokemon[]) {
    const replacement = base.filter(unit => !entering.some(next => family(next) === family(unit) && next.stars > unit.stars))
    const displaced = base.filter(unit => !replacement.includes(unit))
    if (displaced.some(unit => !unit.canBeBenched)) return -Infinity
    const remove = Math.max(0, replacement.length + entering.length - capacity)
    if (!remove) return score(replacement.concat(entering)) - baseline
    let best = -Infinity
    for (let i = 0; i < replacement.length; i++) {
      if (!replacement[i].canBeBenched) continue
      const partial = replacement.filter((_, index) => i !== index)
      if (remove === 1) best = Math.max(best, score(partial.concat(entering)) - baseline)
      if (remove === 2) for (let j = i; j < partial.length; j++) {
        if (partial[j].canBeBenched) best = Math.max(best, score(partial.filter((_, index) => j !== index).concat(entering)) - baseline)
      }
    }
    return best
  }

  function evaluate(packageRoutes: Route[]) {
    const now = gain(lineup, currentScore, slots, packageRoutes.map(route => route.now))
    const future = gain(next, nextScore, projectedSlots, packageRoutes.map(route => route.future))
    const confidence = packageRoutes.reduce((confidence, route) => {
      if (!route.remaining) return confidence
      if (stage >= 23 && route.remaining >= 2) return confidence * 0.12
      const rarity = route.offer.rarity
      return confidence * (rarity === Rarity.EPIC || rarity === Rarity.ULTRA ? 0.48 : 0.67) ** route.remaining
    }, 1)
    const cost = packageRoutes.reduce((sum, route) => sum + route.cost, 0)
    const sameNamesAlreadyFielded = packageRoutes.every(route =>
      lineup.some(unit => unit.name === route.offer.name) && route.remaining > 0)
    const realisticNow = sameNamesAlreadyFielded ? 0 : Math.max(0, now)
    const delayed = Math.max(0, future - realisticNow) * confidence * (hp < 43 ? 0.36 : 0.58)
    return realisticNow + delayed - cost * 0.9 - packageRoutes.length
  }

  const ranked = routes.map(route => ({ route, value: evaluate([route]) })).sort((a, b) => b.value - a.value)
  let best = ranked[0]?.value ?? 0
  let selected = ranked.length ? [ranked[0].route] : []
  // Both moves can matter even if the first needs to wait on the bench.
  const alternatives = ranked.slice(0, 6)
  for (let i = 0; i < alternatives.length; i++) {
    for (let j = i + 1; j < alternatives.length; j++) {
      const a = alternatives[i].route
      const b = alternatives[j].route
      if (family(a.offer) === family(b.offer) || a.cost + b.cost > maxSpend) continue
      const value = evaluate([a, b])
      if (value > best) {
        best = value
        selected = [a, b]
      }
    }
  }
  if (best < 1) selected = []
  const desired = new Map(selected.map(route => [route.offer.name,
    owned.filter(unit => unit.name === route.offer.name).length + route.count]))
  const nextUnit = next.find(unit => !lineup.includes(unit))
  const levelGain = nextScore - currentScore
  const saveForSlot = nextUnit && projectedSlots > slots && hp >= 48 && levelGain >= 17 &&
    options.levelCost !== undefined && options.levelCost > options.cash &&
    options.nextLevelCost !== undefined && options.nextLevelCost <= options.cash + options.nextIncome
    ? Math.max(0, options.nextLevelCost - options.nextIncome) : 0
  // A thin shop must not sell a previously assembled one-away pair.
  const existingInvestments = [...groups.values()].flatMap(stock => {
    if (stock.length < 2 || !stock.some(unit => unit.positionY === 0)) return []
    const evolved = forecast(stock[0], stock)
    if (!evolved || evolved.required - stock.length !== 1) return []
    const upside = gain(next, nextScore, projectedSlots, [evolved.unit])
    return upside >= 9 ? [{ name: stock[0].name, upside }] : []
  }).sort((a, b) => b.upside - a.upside).slice(0, 2)
  return {
    desired,
    protected: new Set([...desired.keys(), ...existingInvestments.map(({ name }) => name), ...(nextUnit ? [nextUnit.name] : [])]),
    saveForSlot,
    fieldNextSlot: projectedSlots > slots && levelGain >= 15
  }
}
