//! port of core/abilities/power-hug.ts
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

pub struct PowerHugStrategy;

impl AbilityStrategy for PowerHugStrategy {
    // port of power-hug.ts:PowerHugStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        let d = by_stars(&[3000.0, 3000.0, 6000.0, 10000.0], sim[pokemon].stars, 10000.0);
        status::trigger_locked(sim, target, d);
        status::trigger_paralysis(sim, target, d, Some(pokemon), false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POWER_HUG, PowerHugStrategy);
}
