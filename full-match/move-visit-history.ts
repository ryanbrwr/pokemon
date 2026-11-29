import { OnChangePositionEffect, OnSpotlightChangeEffect } from "../.full-upstream/app/core/effects/effect"
import { PassiveEffects } from "../.full-upstream/app/core/effects/passives"
import { EvolutionRuleType } from "../.full-upstream/app/types/EvolutionRules"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import type Player from "../.full-upstream/app/models/colyseus-models/player"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import type { Action } from "./room"

export const visitFeatures = [
  "same-layout", "new-layout", "repeat-in-current-context", "repeat-in-older-context",
  "same-field-layout", "field-bench-crossing", "visit-count", "recent-visit",
  "exact-return-to-previous-layout", "repeat-under-health-pressure", "repeat-late",
] as const
export const visitWidth = visitFeatures.length

const width = 8
const rows = 4
const blank = "\0"
const positionSensitive = new Set([Pkm.DITTO, Pkm.MELTAN, Pkm.MANTYKE, Pkm.REMORAID, Pkm.PIKACHU_SURFER])

export function ordinaryPositionChange(unit: Pokemon) {
  return !positionSensitive.has(unit.name) && unit.evolutionRule.type !== EvolutionRuleType.PLACEMENT &&
    !PassiveEffects[unit.passive]?.some(effect =>
      effect instanceof OnChangePositionEffect || effect instanceof OnSpotlightChangeEffect)
}

function cell(x: number, y: number) {
  return Number.isInteger(x) && Number.isInteger(y) && x >= 0 && x < width && y >= 0 && y < rows
    ? x + y * width : -1
}

type Visit = { count: number; last: number }
type Frame = { layout: string; context: string; step: number; units: Map<number, Pokemon> }
export type VisitTarget = { layout: string; features: number[] }

function exchange(layout: string, a: number, b: number) {
  if (a === b) return layout
  const lower = Math.min(a, b)
  const upper = Math.max(a, b)
  return layout.slice(0, lower) + layout[upper] + layout.slice(lower + 1, upper) +
    layout[lower] + layout.slice(upper + 1)
}

function materialContext(player: Player, units: Pokemon[]) {
  return JSON.stringify([
    player.life, player.money, player.experienceManager.level, player.experienceManager.experience,
    player.shopLocked, player.shopFreeRolls, player.gameStats.rerollCount, [...player.shop], [...player.items].sort(),
    player.choices.map(choice => choice.id), units.sort((a, b) => a.id.localeCompare(b.id)).map(unit => [
      unit.id, unit.name, unit.stars, unit.maxHP, unit.atk, unit.def, unit.speDef, unit.ap, unit.range,
      unit.skill, unit.passive, [...unit.items].sort(), [...unit.dishes].sort(), [...unit.types].sort(),
    ]),
  ])
}

export class LayoutHistory {
  private stage = -1
  private ids = new Map<string, string>()
  private layouts = new Map<string, Visit>()
  private contexts = new Map<string, Map<string, Visit>>()
  private current?: Frame
  private priorLayout?: string
  private steps = 0

  observe(player: Player, stage: number) {
    if (this.stage !== stage) {
      this.stage = stage
      this.ids.clear()
      this.layouts.clear()
      this.contexts.clear()
      this.current = undefined
      this.priorLayout = undefined
      this.steps = 0
    }
    const units = [...player.board.values()]
    const cells = Array<string>(width * rows).fill(blank)
    const occupants = new Map<number, Pokemon>()
    for (const unit of units) {
      const slot = cell(unit.positionX, unit.positionY)
      if (slot < 0 || occupants.has(slot)) return
      let code = this.ids.get(unit.id)
      if (!code) {
        // The ID map is stage-local, with one stable character per unit.
        code = String.fromCharCode(this.ids.size + 1)
        this.ids.set(unit.id, code)
      }
      cells[slot] = code
      occupants.set(slot, unit)
    }
    const layout = cells.join("")
    const context = materialContext(player, units)
    if (this.current?.layout === layout && this.current.context === context) return this.current
    this.priorLayout = this.current?.layout
    const step = ++this.steps
    const bump = (visits: Map<string, Visit>) => visits.set(layout, {
      count: (visits.get(layout)?.count ?? 0) + 1, last: step,
    })
    bump(this.layouts)
    let scoped = this.contexts.get(context)
    if (!scoped) {
      scoped = new Map()
      this.contexts.set(context, scoped)
    }
    bump(scoped)
    const frame = { layout, context, step, units: occupants }
    this.current = frame
    return frame
  }

  project(player: Player, frame: Frame, action: Action): VisitTarget | undefined {
    if ((action.type !== "move" && action.type !== "switch") ||
        !action.id || action.x === undefined || action.y === undefined) return
    const source = player.board.get(action.id)
    if (!source || !ordinaryPositionChange(source)) return
    const from = cell(source.positionX, source.positionY)
    const to = cell(action.x, action.y)
    const target = frame.units.get(to)
    if (from < 0 || to < 0 || target && (action.type === "switch" || !ordinaryPositionChange(target))) return
    const layout = exchange(frame.layout, from, to)
    const unchanged = layout === frame.layout
    const absolute = this.layouts.get(layout)
    const scoped = this.contexts.get(frame.context)?.get(layout)
    const repeat = Number(!unchanged && !!scoped)
    // Town healing can raise life above 100. Terminal damage can take it below zero.
    const healthPressure = Math.max(0, Math.min(1, 1 - player.life / 100))
    return {
      layout,
      features: [
        Number(unchanged), Number(!absolute), repeat, Number(!unchanged && !!absolute && !scoped),
        Number(layout.slice(width) === frame.layout.slice(width)), Number((from < width) !== (to < width)),
        unchanged ? 0 : Math.log1p(Math.min(7, absolute?.count ?? 0)) / Math.log(8),
        unchanged || !absolute ? 0 : 1 / (frame.step - absolute.last),
        Number(!unchanged && layout === this.priorLayout), repeat * healthPressure,
        repeat * Math.min(1, this.stage / 30),
      ],
    }
  }
}
