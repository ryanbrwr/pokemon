//! port of core/abilities/grassy-surge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, Synergy};
use crate::js::by_stars;

pub struct GrassySurgeStrategy;

impl AbilityStrategy for GrassySurgeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of grassy-surge.ts:GrassySurgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = by_stars(&[5.0, 5.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if ally != pokemon && sim[pokemon].team == sim[ally].team && ally.has_synergy(sim, Synergy::GRASS) {
                        ally.add_attack(sim, buff, pokemon, 1.0, crit, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GRASSY_SURGE, GrassySurgeStrategy);
}
