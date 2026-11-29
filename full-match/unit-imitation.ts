import type { Action, TrainingRoom } from "./room"
import type { Option } from "./reinforcement"

export type UnitContext = Pick<ReturnType<TrainingRoom["snapshot"]>, "board" | "shop" | "items" | "choices">
type Unit = UnitContext["board"][number]
type Sparse = readonly [column: number, value: number][]
type Head = Partial<Record<Option["kind"], number[]>>
export type UnitImitation = { version: 1; kind: Head; target: Head }
export const unitFeatureWidth = 1024
const numericWidth = 32

export function validUnitImitation(model: UnitImitation) {
  return model?.version === 1 && [model.kind, model.target].every(head =>
    head && typeof head === "object" && !Array.isArray(head) && Object.values(head).every(row =>
      Array.isArray(row) && row.length === unitFeatureWidth && row.every(weight => Number.isFinite(weight) && Math.abs(weight) <= 8)))
}

export function unitContext(room: TrainingRoom, player: Parameters<TrainingRoom["snapshot"]>[0]): UnitContext {
  const { board, shop, items, choices } = room.snapshot(player)
  return { board, shop, items, choices }
}

function hashed(features: Map<number, number>, key: string, value = 1) {
  let hash = 2166136261
  for (let i = 0; i < key.length; i++) hash = Math.imul(hash ^ key.charCodeAt(i), 16777619)
  const column = numericWidth + (hash >>> 0) % (unitFeatureWidth - numericWidth)
  features.set(column, (features.get(column) ?? 0) + (hash < 0 ? -value : value))
}

function numeric(features: Map<number, number>, values: readonly number[]) {
  features.set(0, 1)
  for (const [index, value] of values.slice(0, numericWidth - 1).entries()) {
    if (value) features.set(index + 1, value)
  }
}

function zone(unit: Unit) {
  return unit.y ? "field" : "bench"
}

function describe(features: Map<number, number>, role: string, unit: Unit | undefined, scale: number) {
  if (!unit) return
  const lane = unit.x < 3 ? "left" : unit.x > 4 ? "right" : "center"
  const slot = role + "/" + zone(unit)
  hashed(features, slot + "/species/" + unit.name, scale)
  hashed(features, slot + "/species-stars/" + unit.name + "/" + unit.stars, scale)
  hashed(features, slot + "/role-row/" + Number(unit.range > 1) + "/" + unit.y, scale)
  hashed(features, slot + "/position/" + unit.x + "/" + unit.y, scale)
  hashed(features, slot + "/species-lane-row/" + unit.name + "/" + lane + "/" + unit.y, scale)
  for (const item of unit.items) {
    hashed(features, slot + "/item/" + item, scale)
    hashed(features, slot + "/species-item/" + unit.name + "/" + item, scale)
  }
  for (const trait of unit.traits) hashed(features, slot + "/trait/" + trait, scale)
}

export function imitationFeatures(context: UnitContext, state: readonly number[], extra?: readonly number[]) {
  const kind = new Map<number, number>()
  numeric(kind, [...state, ...(extra ?? [])])
  const byId = new Map(context.board.map(unit => [unit.id, unit]))
  const bySquare = new Map(context.board.map(unit => [unit.x + 8 * unit.y, unit]))
  const scale = 1 / Math.sqrt(Math.max(context.board.length, 1))
  for (const unit of context.board) describe(kind, "own", unit, scale)
  for (const offer of context.shop ?? []) {
    if (!offer.cost) continue
    hashed(kind, "shop/" + offer.name, .5)
    for (const trait of offer.traits) hashed(kind, "shop-trait/" + trait, .25)
  }
  for (const item of context.items ?? []) hashed(kind, "inventory/" + item, .5)

  function target(action: Action, option: Option): Sparse {
    const features = new Map<number, number>()
    numeric(features, option.details ?? [])
    const source = byId.get(action.id)
    const destination = action.y === undefined || action.x === undefined
      ? undefined : bySquare.get(action.x + 8 * action.y)
    describe(features, "source", source, .5)
    describe(features, "target", destination, .5)
    if (action.item) hashed(features, "action-item/" + action.item)
    if (action.other) hashed(features, "action-item/" + action.other)
    if (action.type === "buy" || action.type === "remove") {
      const offer = context.shop?.[action.index!]
      if (offer) {
        hashed(features, "offer/" + offer.name)
        const copies = context.board.filter(unit => unit.name === offer.name)
        hashed(features, "offer-copies/" + Math.min(3, copies.length))
        for (const unit of copies) describe(features, "owned-offer", unit, .5)
      }
    }
    if (action.type === "choice") {
      const choice = context.choices?.find(entry => entry.id === action.id)
      const reward = choice?.pokemon[action.index!] ?? choice?.items[action.index!]
      if (reward) hashed(features, "reward/" + reward)
    }
    if (action.y !== undefined && source) {
      hashed(features, "placement/" + source.name + "/" + action.y)
      hashed(features, "range-row/" + Number(source.range > 1) + "/" + action.y)
    }
    return [...features]
  }

  return { kind: [...kind] as Sparse, target }
}

export function sparseDot(weights: readonly number[] | undefined, features: Sparse) {
  return weights?.length ? features.reduce((sum, [column, value]) => sum + weights[column] * value, 0) : 0
}

export function annotateUnitImitation(model: UnitImitation, context: UnitContext, state: number[], extra: number[] | undefined,
  actions: Action[], options: Option[], targetKind?: Option["kind"]) {
  const features = imitationFeatures(context, state, extra)
  const kindScores = new Map<Option["kind"], number>()
  for (const [index, option] of options.entries()) {
    let score = kindScores.get(option.kind)
    if (score === undefined) {
      score = sparseDot(model.kind[option.kind], features.kind)
      kindScores.set(option.kind, score)
    }
    option.imitationKind = score
    if (model.target[option.kind] && (targetKind === undefined || targetKind === option.kind)) {
      option.imitationTarget = sparseDot(model.target[option.kind], features.target(actions[index], option))
    }
  }
}
