//! port of core/abilities/ice-spinner.ts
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

pub struct IceSpinnerStrategy;

impl AbilityStrategy for IceSpinnerStrategy {
    // port of ice-spinner.ts:IceSpinnerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, true);
        let mut delay = 0.0;
        for cell in cells {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    board::clear_board_effect(sim, cell.x, cell.y, None);
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            let (px, py, vx, vy) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[v].position_x, sim[v].position_y);
                            let orientation = board::orientation(sim, px, py, vx, vy, pokemon, None);
                            let knockback_cell = sim.board.get_knock_back_place(vx, vy, orientation);
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            if let Some((kx, ky)) = knockback_cell {
                                v.move_to(sim, kx, ky, true);
                                sim[v].cooldown = 500.0;
                            }
                        }
                    }
                },
                delay,
            ));
            delay += 100.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ICE_SPINNER, IceSpinnerStrategy);
}
