//! port of core/abilities/victory-dance.ts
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

pub struct VictoryDanceStrategy;

impl AbilityStrategy for VictoryDanceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of victory-dance.ts:VictoryDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, true, prevent);
        pokemon.add_attack(sim, 3.0, pokemon, 1.0, crit, false);
        pokemon.add_defense(sim, 3.0, pokemon, 1.0, crit, false);
        pokemon.add_speed(sim, 10.0, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::VICTORY_DANCE, VictoryDanceStrategy);
}
