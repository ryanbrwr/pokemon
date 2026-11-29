//! port of core/abilities/abilities.ts:MimicStrategy
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct MimicStrategy;

impl AbilityStrategy for MimicStrategy {
    // port of abilities.ts:MimicStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let Some(t) = target else {
            default_process(sim, pokemon, target, crit, prevent);
            return;
        };
        let skill = sim[t].skill;
        if !crate::data::data().inimitable_abilities.contains(&skill) {
            crate::abilities::process(sim, skill, pokemon, target, crit, false);
        } else {
            default_process(sim, pokemon, target, crit, prevent);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MIMIC, MimicStrategy);
}
