//! port of core/abilities/oblivion-wing.ts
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

pub struct OblivionWingStrategy;

impl AbilityStrategy for OblivionWingStrategy {

    // port of oblivion-wing.ts:OblivionWingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[90.0, 120.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        let taken_damage = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true).taken_damage;
        if taken_damage > 0.0 {
            pokemon.handle_heal(sim, js::round(0.75 * taken_damage), pokemon, 0.0, false);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OBLIVION_WING, OblivionWingStrategy);
}
