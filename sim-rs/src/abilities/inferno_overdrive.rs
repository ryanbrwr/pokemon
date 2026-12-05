//! port of core/abilities/inferno-overdrive.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use std::rc::Rc;

pub struct InfernoOverdriveStrategy;

impl AbilityStrategy for InfernoOverdriveStrategy {
    // port of inferno-overdrive.ts:InfernoOverdriveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let cells = sim.board.get_cells_in_radius(sim[pokemon].target_x, sim[pokemon].target_y, 2.0, true);
                for cell in cells {
                    if let Some(enemy) = cell.value {
                        if sim[enemy].team != sim[pokemon].team {
                            let ty = if sim[enemy].status.burn { AttackType::TRUE } else { AttackType::SPECIAL };
                            enemy.handle_special_damage(sim, damage, ty, Some(pokemon), crit, true);
                            status::trigger_burn(sim, enemy, 5000.0, Some(pokemon));
                        }
                    }
                }
            },
            500.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::INFERNO_OVERDRIVE, InfernoOverdriveStrategy);
}
