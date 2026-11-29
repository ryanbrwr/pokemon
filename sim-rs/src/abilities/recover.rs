//! port of core/abilities/recover.ts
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

pub struct RecoverStrategy;

impl AbilityStrategy for RecoverStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of recover.ts:RecoverStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let heal = by_stars(&[25.0, 25.0, 50.0, 100.0], sim[pokemon].stars, 100.0) / 100.0 * sim[pokemon].max_hp;
        pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RECOVER, RecoverStrategy);
}
