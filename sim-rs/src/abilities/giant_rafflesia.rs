//! port of core/abilities/giant-rafflesia.ts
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

pub struct GiantRafflesiaStrategy;

impl AbilityStrategy for GiantRafflesiaStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of giant-rafflesia.ts:GiantRafflesiaStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage_melee = by_stars(&[15.0, 25.0, 40.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
        let damage_projectile = by_stars(&[20.0, 40.0, 80.0, 120.0, 180.0], sim[pokemon].stars, 180.0);
        let nb_hits = 5;
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let total_duration = 3000.0;
        let spawn_delay = 500.0;
        let Some((rx, ry)) = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team) else { return };
        for hit in 0..nb_hits {
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    let team = sim[pokemon].team;
                    let cells = sim.board.get_adjacent_cells(rx, ry, true);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != team {
                                v.handle_special_damage(sim, damage_melee, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                    // launch projectile
                    let team = sim[pokemon].team;
                    let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team != team).collect();
                    let Some(random_enemy) = sim.pick_random_in(&enemies) else { return };
                    let (ptx, pty) = (sim[random_enemy].position_x, sim[random_enemy].position_y);
                    if sim[pokemon].hp > 0.0 {
                        sim.commands.push(SimulationCommand::delayed(
                            move |sim| {
                                if let Some(enemy_on_cell) = sim.board.get_entity_on_cell(ptx, pty) {
                                    if sim[enemy_on_cell].team != sim[pokemon].team {
                                        enemy_on_cell.handle_special_damage(sim, damage_projectile, AttackType::SPECIAL, Some(pokemon), crit, true);
                                        status::trigger_paralysis(sim, enemy_on_cell, 5000.0, Some(pokemon), false);
                                    }
                                }
                            },
                            1000.0,
                        ));
                    }
                },
                js::round(spawn_delay + (hit as f64 * (total_duration - spawn_delay)) / nb_hits as f64),
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GIANT_RAFFLESIA, GiantRafflesiaStrategy);
}
