//! port of core/abilities/tailwind.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct TailwindStrategy;

impl AbilityStrategy for TailwindStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of tailwind.ts:TailwindStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = by_stars(&[5.0, 10.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        // board.forEach reads cells live
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team == sim[ally].team {
                        ally.add_speed(sim, buff, pokemon, 1.0, crit, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TAILWIND, TailwindStrategy);
}
