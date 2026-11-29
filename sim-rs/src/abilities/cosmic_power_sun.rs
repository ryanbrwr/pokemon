//! port of core/abilities/cosmic-power-sun.ts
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

pub struct CosmicPowerSunStrategy;

impl AbilityStrategy for CosmicPowerSunStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of cosmic-power-sun.ts:CosmicPowerSunStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let atk_buff_multiplier = by_stars(&[0.25, 0.25, 0.25, 0.5], sim[pokemon].stars, 0.5);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if ally != pokemon && sim[ally].team == sim[pokemon].team {
                        let v = atk_buff_multiplier * sim[ally].base_atk;
                        ally.add_attack(sim, v, pokemon, 1.0, crit, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::COSMIC_POWER_SUN, CosmicPowerSunStrategy);
}
