//! port of core/abilities/lunar-blessing.ts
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

pub struct LunarBlessingStrategy;

impl AbilityStrategy for LunarBlessingStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of lunar-blessing.ts:LunarBlessingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team == sim[ally].team {
                        if sim[ally].hp < sim[ally].max_hp {
                            let heal = (by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0) / 100.0) * sim[ally].max_hp;
                            ally.handle_heal(sim, heal, pokemon, 1.0, crit);
                        }
                        status::clear_negative_status(sim, ally, Some(pokemon));
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LUNAR_BLESSING, LunarBlessingStrategy);
}
