//! port of core/abilities/charm.ts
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

pub struct CharmStrategy;

impl AbilityStrategy for CharmStrategy {

    // port of charm.ts:CharmStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let attack_reduce = by_stars(&[2.0, 3.0, 4.0, 8.0], sim[pokemon].stars, 8.0);
        target.add_attack(sim, -attack_reduce, pokemon, 1.0, crit, false);
        status::trigger_charm(sim, target, 3000.0, Some(pokemon), false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CHARM, CharmStrategy);
}
