//! port of core/abilities/headlong-rush.ts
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

pub struct HeadlongRushStrategy;

// port of utils/number.ts:calcAngleDegrees
fn calc_angle_degrees(x: f64, y: f64) -> f64 {
    (js::atan2(y, x) * 180.0) / std::f64::consts::PI
}

impl AbilityStrategy for HeadlongRushStrategy {
    // port of headlong-rush.ts:HeadlongRushStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let final_target_damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let damage_on_the_path = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let Some(main_target) = farthest_coordinate.map(|f| f.target).or(target) else { return };
        let mut targets_hit: Vec<Eid> = vec![main_target];

        if let Some(fc) = farthest_coordinate {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, fc.x, fc.y);
            for cell in cells {
                let Some(v) = cell.value else { continue };
                if sim[v].team != sim[pokemon].team {
                    if !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                    // Lose 1 def and spe def per enemy hit
                    pokemon.add_defense(sim, -1.0, pokemon, 0.0, false, false);
                    pokemon.add_special_defense(sim, -1.0, pokemon, 0.0, false, false);

                    // Push targets back 1 tile horizontally
                    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                    let rush_angle = calc_angle_degrees((fc.x - px) as f64, (fc.y - py) as f64);
                    let target_angle = calc_angle_degrees((sim[v].position_x - px) as f64, (sim[v].position_y - py) as f64);
                    let dx = (if rush_angle > 180.0 { -1 } else { 1 }) * (if target_angle < rush_angle { 1 } else { -1 });
                    let new_x = cell.x + dx;
                    if sim.board.is_on_board(new_x, cell.y) && sim.board.get_entity_on_cell(new_x, cell.y).is_none() {
                        v.move_to(sim, new_x, cell.y, true);
                        sim[v].cooldown = 500.0;
                    }
                }
            }
            pokemon.move_to(sim, fc.x, fc.y, false);
        }

        for t in targets_hit {
            let d = if t == main_target { final_target_damage } else { damage_on_the_path };
            t.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HEADLONG_RUSH, HeadlongRushStrategy);
}
