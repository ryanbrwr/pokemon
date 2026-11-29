//! port of core/abilities/happy-hour.ts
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

pub struct HappyHourStrategy;

impl AbilityStrategy for HappyHourStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of happy-hour.ts:HappyHourStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = by_stars(&[2.0, 4.0, 7.0, 10.0], sim[pokemon].stars, 10.0);
        // board.forEach reads cells live
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team == sim[ally].team {
                        ally.add_attack(sim, buff, pokemon, 1.0, crit, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HAPPY_HOUR, HappyHourStrategy);
}
