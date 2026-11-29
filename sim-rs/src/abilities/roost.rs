//! port of core/abilities/roost.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct RoostStrategy;

impl AbilityStrategy for RoostStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of roost.ts:RoostStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let shield = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        pokemon.fly_away(sim, Some(false), None);
        status::trigger_sleep(sim, pokemon, 1000.0);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROOST, RoostStrategy);
}
