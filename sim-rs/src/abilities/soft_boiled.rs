//! port of core/abilities/soft-boiled.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct SoftBoiledStrategy;

impl AbilityStrategy for SoftBoiledStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of soft-boiled.ts:SoftBoiledStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let shield = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        for tg in sim.board.entities() {
            if sim[pokemon].team == sim[tg].team {
                tg.add_shield(sim, shield, pokemon, 1.0, crit);
                status::clear_negative_status(sim, tg, Some(pokemon));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SOFT_BOILED, SoftBoiledStrategy);
}
