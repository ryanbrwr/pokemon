//! port of core/abilities/harden.ts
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

pub struct HardenStrategy;

impl AbilityStrategy for HardenStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of harden.ts:HardenStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let def_gain = by_stars(&[4.0, 8.0, 12.0, 24.0], sim[pokemon].stars, 24.0);
        pokemon.add_defense(sim, def_gain, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HARDEN, HardenStrategy);
}
