//! port of core/abilities/psychic-surge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, Synergy};
use crate::js::by_stars;

pub struct PsychicSurgeStrategy;

impl AbilityStrategy for PsychicSurgeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of psychic-surge.ts:PsychicSurgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if ally != pokemon && sim[pokemon].team == sim[ally].team && ally.has_synergy(sim, Synergy::PSYCHIC) {
                        let shield = by_stars(&[20.0, 25.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
                        ally.add_shield(sim, shield, pokemon, 1.0, crit);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYCHIC_SURGE, PsychicSurgeStrategy);
}
