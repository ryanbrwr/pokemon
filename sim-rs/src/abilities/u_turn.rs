//! port of core/abilities/u-turn.ts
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

pub struct UTurnStrategy;

impl AbilityStrategy for UTurnStrategy {
    // port of u-turn.ts:UTurnStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let shield = by_stars(&[15.0, 30.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        pokemon.move_to(sim, tx, ty, true);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        status::trigger_charm(sim, target, 1000.0, Some(pokemon), false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::U_TURN, UTurnStrategy);
}
