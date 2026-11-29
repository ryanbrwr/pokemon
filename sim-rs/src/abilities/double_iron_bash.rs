//! port of core/abilities/double-iron-bash.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;

pub struct DoubleIronBashStrategy;



impl AbilityStrategy for DoubleIronBashStrategy {
    // port of double-iron-bash.ts:DoubleIronBashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[1.5, 1.5, 1.5, 3.0], sim[pokemon].stars, 3.0);
        let damage = js::round(sim[pokemon].atk * damage_multiplier);
        target.handle_special_damage(sim, damage, AttackType::PHYSICAL, Some(pokemon), crit, true);
        target.handle_special_damage(sim, damage, AttackType::PHYSICAL, Some(pokemon), crit, true);
        status::trigger_flinch_on(sim, target, pokemon, 3000.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DOUBLE_IRON_BASH, DoubleIronBashStrategy);
}
