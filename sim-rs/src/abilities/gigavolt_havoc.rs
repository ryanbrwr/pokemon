//! port of core/abilities/gigavolt-havoc.ts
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

pub struct GigavoltHavocStrategy;

impl AbilityStrategy for GigavoltHavocStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of gigavolt-havoc.ts:GigavoltHavocStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage_zone = by_stars(&[15.0, 25.0, 40.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
        let damage_burst = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
        let pp_burn = 5.0;
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|v| sim[*v].team != team).collect();
        // average() of no enemy is NaN: the zone loops then never run (the hit commands still exist)
        let zone: Option<(i32, i32)> = if enemies.is_empty() {
            None
        } else {
            let n = enemies.len() as f64;
            let ax = enemies.iter().fold(0.0, |a, e| a + sim[*e].position_x as f64) / n;
            let ay = enemies.iter().fold(0.0, |a, e| a + sim[*e].position_y as f64) / n;
            Some((js::round(ax - 1.5) as i32, js::round(ay - 1.5) as i32))
        };
        let (w, h) = (4, 4);
        if let Some((zx, zy)) = zone {
            for y in zy..zy + h {
                for x in zx..zx + w {
                    if sim.board.is_on_board(x, y) {
                        let is_on_center = x > zx && x < zx + w - 1 && y > zy && y < zy + h - 1;
                        if let Some(e) = sim.board.get_entity_on_cell(x, y) {
                            if is_on_center && sim[e].team != sim[pokemon].team {
                                e.handle_special_damage(sim, damage_burst, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                }
            }
        }
        let nb_hits = 5;
        let total_duration = 2000.0;
        for hit in 0..nb_hits {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let Some((zx, zy)) = zone else { return };
                    for y in zy..zy + h {
                        for x in zx..zx + w {
                            if sim.board.is_on_board(x, y) {
                                if let Some(e) = sim.board.get_entity_on_cell(x, y) {
                                    if sim[e].team != sim[pokemon].team {
                                        e.handle_special_damage(sim, damage_zone, AttackType::SPECIAL, Some(pokemon), crit, true);
                                        e.add_pp(sim, -pp_burn, pokemon, 0.0, false);
                                    }
                                }
                            }
                        }
                    }
                },
                (hit as f64 * total_duration) / nb_hits as f64,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GIGAVOLT_HAVOC, GigavoltHavocStrategy);
}
