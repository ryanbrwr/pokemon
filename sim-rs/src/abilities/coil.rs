//! port of core/abilities/coil.ts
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

pub struct CoilStrategy;

impl AbilityStrategy for CoilStrategy {
    // port of coil.ts:CoilStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        status::trigger_locked(sim, target, 3000.0);
        status::trigger_paralysis(sim, target, 3000.0, Some(pokemon), false);
        let atk_buff = by_stars(&[3.0, 5.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        let def_buff = by_stars(&[3.0, 5.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        pokemon.add_attack(sim, atk_buff, pokemon, 1.0, crit, false);
        pokemon.add_defense(sim, def_buff, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::COIL, CoilStrategy);
}
