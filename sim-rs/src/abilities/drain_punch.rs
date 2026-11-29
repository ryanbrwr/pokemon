//! port of core/abilities/drain-punch.ts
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

pub struct DrainPunchStrategy;

impl AbilityStrategy for DrainPunchStrategy {

    // port of drain-punch.ts:DrainPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[2.0, 2.0, 3.0, 4.0], sim[pokemon].stars, 4.0);
        let heal_multiplier = 2.0;
        let result = target.handle_special_damage(sim, sim[pokemon].atk * damage_multiplier, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.handle_heal(sim, result.taken_damage * heal_multiplier, pokemon, 0.0, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAIN_PUNCH, DrainPunchStrategy);
}
