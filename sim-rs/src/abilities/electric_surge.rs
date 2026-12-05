//! port of core/abilities/electric-surge.ts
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

pub struct ElectricSurgeStrategy;

impl AbilityStrategy for ElectricSurgeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of electric-surge.ts:ElectricSurgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if ally != pokemon && sim[pokemon].team == sim[ally].team && ally.has_synergy(sim, Synergy::ELECTRIC) {
                        ally.add_speed(sim, buff, pokemon, 1.0, crit, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ELECTRIC_SURGE, ElectricSurgeStrategy);
}
