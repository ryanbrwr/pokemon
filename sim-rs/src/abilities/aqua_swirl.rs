//! port of core/abilities/aqua-swirl.ts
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

pub struct AquaSwirlStrategy;

impl AbilityStrategy for AquaSwirlStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of aqua-swirl.ts:AquaSwirlStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[3.0, 6.0, 9.0, 12.0], sim[pokemon].stars, 12.0);
        let heal = by_stars(&[5.0, 10.0, 15.0, 20.0], sim[pokemon].stars, 20.0);
        let most_surrounded_coordinate = match get_most_surrounded_coordinate_any_team(sim) {
            Some(c) => c,
            None => match target {
                Some(t) => (sim[t].position_x, sim[t].position_y),
                None => {
                    // upstream dereferences a null target here and throws
                    sim.unsupported("ability:AQUA_SWIRL:null-target");
                    return;
                }
            },
        };
        let ticks = [500.0, 1000.0, 1500.0, 2000.0, 2500.0, 3000.0];
        for (i, &tick) in ticks.iter().enumerate() {
            let is_last = i == ticks.len() - 1;
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    // Apply heal to allies and damage to enemies in the area
                    let cells = sim.board.get_adjacent_cells(most_surrounded_coordinate.0, most_surrounded_coordinate.1, true);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team == sim[pokemon].team {
                                v.handle_heal(sim, heal, pokemon, 1.0, crit);
                            } else {
                                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                // if last tick, apply infatuation to enemies
                                if is_last {
                                    status::trigger_charm(sim, v, 1000.0, Some(pokemon), false);
                                }
                            }
                        }
                    }
                },
                tick,
            ));
        }
    }
}

// port of pokemon-state.ts:getMostSurroundedCoordinateAvailablePlace with team = undefined
fn get_most_surrounded_coordinate_any_team(sim: &Simulation) -> Option<(i32, i32)> {
    let mut empty: Vec<(i32, i32, i32)> = vec![];
    for c in sim.board.for_each_cell() {
        if c.value.is_none() {
            let n = sim.board.get_adjacent_cells(c.x, c.y, false).iter().filter(|cell| cell.value.is_some()).count() as i32;
            empty.push((c.x, c.y, n));
        }
    }
    empty.sort_by_key(|e| -e.2);
    empty.first().map(|e| (e.0, e.1))
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AQUA_SWIRL, AquaSwirlStrategy);
}
