//! port of core/abilities/shore-up.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct ShoreUpStrategy;

impl AbilityStrategy for ShoreUpStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shore-up.ts:ShoreUpStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let mut heal_factor = by_stars(&[0.2, 0.25, 0.4, 0.8], sim[pokemon].stars, 0.8);
        if sim.weather == Weather::SANDSTORM {
            heal_factor += 0.1;
        }
        let heal = heal_factor * sim[pokemon].max_hp;
        pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHORE_UP, ShoreUpStrategy);
}
