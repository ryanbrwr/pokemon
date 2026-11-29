//! port of core/abilities/teeter-dance.ts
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

pub struct TeeterDanceStrategy;

impl AbilityStrategy for TeeterDanceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of teeter-dance.ts:TeeterDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        pokemon.add_speed(sim, 20.0, pokemon, 1.0, crit, false);
        let confusion_duration = by_stars(&[3.0, 3.0, 3.0, 6.0], sim[pokemon].stars, 6.0) * 1000.0;
        for v in sim.board.entities() {
            status::trigger_confusion(sim, v, confusion_duration, Some(pokemon), false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TEETER_DANCE, TeeterDanceStrategy);
}
