//! port of core/abilities/return.ts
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

pub struct ReturnStrategy;

impl AbilityStrategy for ReturnStrategy {

    // port of return.ts:ReturnStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.add_ability_power(sim, 2.0, pokemon, 0.0, false, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RETURN, ReturnStrategy);
}
