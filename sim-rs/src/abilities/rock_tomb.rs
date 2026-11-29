//! port of core/abilities/rock-tomb.ts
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

pub struct RockTombStrategy;

impl AbilityStrategy for RockTombStrategy {
    // port of rock-tomb.ts:RockTombStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let debuff = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        target.add_speed(sim, -debuff, pokemon, 0.0, false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROCK_TOMB, RockTombStrategy);
}
