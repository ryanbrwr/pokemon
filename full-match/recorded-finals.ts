import { readFileSync } from "node:fs"
import PokemonFactory from "../.full-upstream/app/models/pokemon-factory"
import { Item } from "../.full-upstream/app/types/enum/Item"
import { Pkm } from "../.full-upstream/app/types/enum/Pokemon"
import type { Side } from "../types"

type HumanRecord = { elo: number; place?: number; placement?: number; units: { name: string; items: string[] }[] }
const columns = [3, 4, 2, 5, 1, 6, 0, 7]

export function humanFinals(file: string, min: number, max: number) {
  const records: HumanRecord[] = JSON.parse(readFileSync(file, "utf8"))
  return records.map(record => ({ ...record, place: record.place ?? record.placement ?? 0 })).filter(record => record.elo >= min && record.elo <= max &&
      record.place >= 1 && record.place <= 8 && Array.isArray(record.units) && record.units.length >= 5 && record.units.length <= 10 &&
      record.units.every(unit => Object.hasOwn(Pkm, unit.name) && Array.isArray(unit.items) && unit.items.every(item => Object.hasOwn(Item, item))))
    .map((record, index): { place: number; side: Side } => {
      const count = [0, 0, 0, 0]
      const team = record.units.map(unit => ({ ...unit, model: PokemonFactory.createPokemonFromName(unit.name as Pkm) }))
        .sort((a, b) => b.model.maxHP - a.model.maxHP)
      const units = team.map(({ name, items, model }, id) => {
        const row = model.range <= 1 ? 3 : 1
        const offset = count[row]++
        return { id: String(id), x: columns[offset % columns.length], y: offset < columns.length ? row : 2,
          name, items, stars: model.stars }
      })
      return { place: record.place, side: { name: "Public final " + index, elo: record.elo, units, level: units.length, items: [] } }
    })
}

