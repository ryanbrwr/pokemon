import { hasSynergy } from "../.full-upstream/app/core/synergies"
import type { Pokemon } from "../.full-upstream/app/models/colyseus-models/pokemon"
import { computeSynergies } from "../.full-upstream/app/models/colyseus-models/synergies"
import type { IPokemon } from "../.full-upstream/app/types"
import type { SpecialGameRule } from "../.full-upstream/app/types/enum/SpecialGameRule"
import type { Synergy } from "../.full-upstream/app/types/enum/Synergy"

// v7 computeSynergies calls pkm.hasSynergy(), which plain preview objects lack.
export function previewSynergies(units: IPokemon[], bonusSynergies?: Map<Synergy, number>, specialGameRule?: SpecialGameRule | null) {
  for (const unit of units) {
    if (typeof (unit as Partial<Pokemon>).hasSynergy !== "function") {
      Object.defineProperty(unit, "hasSynergy", { value: (synergy: Synergy) => hasSynergy(unit as Pokemon, synergy), enumerable: false })
    }
  }
  return computeSynergies(units as Pokemon[], bonusSynergies, specialGameRule)
}
