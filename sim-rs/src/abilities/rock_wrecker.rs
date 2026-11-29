//! port of core/abilities/rock-wrecker.ts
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

pub struct RockWreckerStrategy;

impl AbilityStrategy for RockWreckerStrategy {
    // port of rock-wrecker.ts:RockWreckerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[80.0, 160.0, 320.0, 640.0], sim[pokemon].stars, 640.0);
        // upstream: target.status.triggerFlinch(2000, pokemon)
        crate::models::status::trigger_flinch_on(sim, target, pokemon, 2000.0, None);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_fatigue(sim, pokemon, 4000.0, Some(pokemon), false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROCK_WRECKER, RockWreckerStrategy);
}
