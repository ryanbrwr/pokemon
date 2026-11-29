//! port of core/abilities/overdrive.ts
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
use crate::utils::distance::distance_c;

pub struct OverdriveStrategy;

impl AbilityStrategy for OverdriveStrategy {
    // port of overdrive.ts:OverdriveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let cells = sim.board.get_cells_in_radius(sim[target].position_x, sim[target].position_y, 3.0, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let distance = distance_c(cell.x, cell.y, sim[pokemon].position_x, sim[pokemon].position_y) as f64;
                    let base_multiplier = by_stars(&[1.2, 1.2, 1.5, 3.0], sim[pokemon].stars, 3.0);
                    let damage = sim[pokemon].atk * (base_multiplier - 0.2 * (distance - 1.0));
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OVERDRIVE, OverdriveStrategy);
}
