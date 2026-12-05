//! port of core/abilities/devastating-drake.ts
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

pub struct DevastatingDrakeStrategy;

impl AbilityStrategy for DevastatingDrakeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of devastating-drake.ts:DevastatingDrakeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let max_nb_enemies_hit = 6;
        let damage_drake = by_stars(&[30.0, 40.0, 50.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
        let damage_explosion = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
        let flinch_duration = 2000.0;
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team != team).collect();
        let (chain, last_x, last_y) = chain_targets(sim, pokemon, &enemies, max_nb_enemies_hit);
        let n = chain.len();
        for (i, next_enemy) in chain.into_iter().enumerate() {
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    if sim[next_enemy].hp > 0.0 {
                        status::trigger_flinch(sim, next_enemy, flinch_duration, Some(pokemon));
                        next_enemy.handle_special_damage(sim, damage_drake, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                },
                300.0 * i as f64,
            ));
        }
        // final explosion
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let team = sim[pokemon].team;
                let hit: Vec<Eid> = sim.board.get_adjacent_cells(last_x, last_y, true).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
                for v in hit {
                    v.handle_special_damage(sim, damage_explosion, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            300.0 * n as f64,
        ));
    }
}

// the enemy-chaining loop shared by corkscrew-crash.ts / devastating-drake.ts: returns the
// enemies hit in order and the last (x, y)
fn chain_targets(sim: &Simulation, pokemon: Eid, enemies: &[Eid], max_nb_enemies_hit: usize) -> (Vec<Eid>, i32, i32) {
    let mut orientation = sim[pokemon].orientation;
    let (mut last_x, mut last_y) = (sim[pokemon].target_x, sim[pokemon].target_y);
    let mut remaining_targets: Vec<Eid> = enemies.to_vec();
    let mut chain = vec![];
    while !remaining_targets.is_empty() && chain.len() < max_nb_enemies_hit {
        let distances: Vec<i32> = remaining_targets.iter().map(|e| distance_m(last_x, last_y, sim[*e].position_x, sim[*e].position_y)).collect();
        let min_distance = *distances.iter().min().unwrap();
        let enemies_at_min_distance: Vec<Eid> = remaining_targets.iter().zip(&distances).filter(|(_, d)| **d == min_distance).map(|(e, _)| *e).collect();
        let next_enemy = if !enemies_at_min_distance.is_empty() {
            // search again the closest while taking the current orientation into account
            let (vx, vy) = crate::utils::orientation::orientation_vector(orientation);
            let (x2, y2) = (last_x + vx, last_y + vy);
            let distances: Vec<i32> = remaining_targets.iter().map(|e| distance_m(x2, y2, sim[*e].position_x, sim[*e].position_y)).collect();
            let min_distance = *distances.iter().min().unwrap();
            remaining_targets.iter().zip(&distances).find(|(_, d)| **d == min_distance).map(|(e, _)| *e)
        } else {
            enemies_at_min_distance.first().copied()
        };
        let Some(next_enemy) = next_enemy else { break };
        remaining_targets.retain(|e| *e != next_enemy);
        orientation = crate::utils::orientation::get_orientation(last_x as f64, last_y as f64, sim[next_enemy].position_x as f64, sim[next_enemy].position_y as f64);
        chain.push(next_enemy);
        last_x = sim[next_enemy].position_x;
        last_y = sim[next_enemy].position_y;
    }
    (chain, last_x, last_y)
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DEVASTATING_DRAKE, DevastatingDrakeStrategy);
}
