//! port of core/abilities/abilities.ts:AssistStrategy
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

pub struct AssistStrategy;

impl AbilityStrategy for AssistStrategy {
    // port of abilities.ts:AssistStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let inimitable = &crate::data::data().inimitable_abilities;
        let skills: Vec<Ability> = sim
            .board
            .entities()
            .into_iter()
            .filter(|v| sim[*v].team == sim[pokemon].team && !inimitable.contains(&sim[*v].skill))
            .map(|v| sim[v].skill)
            .collect();
        let skill = sim.pick_random_in(&skills);
        if let Some(skill) = skill {
            crate::abilities::process(sim, skill, pokemon, target, crit, false);
        } else {
            default_process(sim, pokemon, target, crit, prevent);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ASSIST, AssistStrategy);
}
