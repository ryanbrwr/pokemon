//! port of core/abilities/all-out-pummeling.ts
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

pub struct AllOutPummelingStrategy;

impl AbilityStrategy for AllOutPummelingStrategy {
    // port of all-out-pummeling.ts:AllOutPummelingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let shield = by_stars(&[30.0, 60.0, 100.0, 150.0, 200.0], sim[pokemon].stars, 200.0);
        pokemon.add_shield(sim, shield, pokemon, 0.0, false);

        for i in 0..8 {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let team = sim[pokemon].team;
                    let enemies_hit: Vec<Eid> = sim
                        .board
                        .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
                        .into_iter()
                        .filter_map(|c| c.value)
                        .filter(|v| sim[*v].team != team && sim[*v].hp > 0.0)
                        .collect();
                    let enemy_hit = sim.pick_random_in(&enemies_hit).unwrap_or(target);
                    let damage = by_stars(&[30.0, 40.0, 50.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
                    enemy_hit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    // broadcastAbility({ skill: pickRandomIn([4 animations]), ... }): keep the draw
                    sim.pick_random_in(&[0, 1, 2, 3]);
                },
                i as f64 * 100.0,
            ));
        }

        let (py, ty) = (sim[pokemon].position_y, sim[target].position_y);
        let direction = if py < ty {
            Orientation::UP
        } else if py > ty {
            Orientation::DOWN
        } else if sim[pokemon].team == Team::RED_TEAM {
            Orientation::DOWN
        } else {
            Orientation::UP
        };
        let down = direction == Orientation::DOWN;

        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                // finish by a devastating punch that knocks back all enemies in a 3-wide column
                for dx in -1..=1 {
                    let x = sim[pokemon].position_x + dx;
                    if x < 0 || x >= sim.board.columns {
                        continue;
                    }
                    let mut y = if down { 0 } else { sim.board.rows - 1 };
                    while if down { y <= sim[pokemon].position_y } else { y >= sim[pokemon].position_y } {
                        if let Some(entity_on_cell) = sim.board.get_entity_on_cell(x, y) {
                            if sim[entity_on_cell].team != sim[pokemon].team {
                                let damage = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
                                entity_on_cell.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                // knockback the entity to the farthest cell
                                let mut new_y = y + if down { -1 } else { 1 };
                                while new_y >= 0 && new_y < sim.board.rows && sim.board.get_entity_on_cell(x, new_y).is_none() {
                                    new_y += if down { -1 } else { 1 };
                                }
                                if new_y >= 0 && new_y < sim.board.rows && sim.board.get_entity_on_cell(x, new_y).is_none() {
                                    entity_on_cell.move_to(sim, x, new_y, true);
                                }
                            }
                        }
                        y += if down { 1 } else { -1 };
                    }
                }
            },
            1000.0,
        ));

        pokemon.reset_cooldown(sim, 1500.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ALL_OUT_PUMMELING, AllOutPummelingStrategy);
}
