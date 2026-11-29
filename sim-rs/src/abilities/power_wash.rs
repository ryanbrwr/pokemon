//! port of core/abilities/power-wash.ts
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

pub struct PowerWashStrategy;

impl AbilityStrategy for PowerWashStrategy {
    // port of power-wash.ts:PowerWashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[80.0, 120.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        // Map<row, {y, hp, enemyCount}> in insertion order
        let mut hp_enemies_by_row: Vec<(i32, f64, f64)> = vec![];
        for y in 0..BOARD_HEIGHT {
            for cell in sim.board.get_cells_in_row(y) {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        if let Some(entry) = hp_enemies_by_row.iter_mut().find(|e| e.0 == y) {
                            entry.1 += sim[v].hp;
                            entry.2 += 1.0;
                        } else {
                            hp_enemies_by_row.push((y, sim[v].hp, 1.0));
                        }
                    }
                }
            }
        }
        let mut sorted_rows = hp_enemies_by_row;
        sorted_rows.sort_by(|a, b| (b.1 - a.1).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
        if sorted_rows.is_empty() {
            return;
        }
        let target_row = sorted_rows[0].0;
        let drop_damage = if sorted_rows[0].2 > 0.0 { js::ceil(damage / sorted_rows[0].2) / 2.0 } else { 0.0 };
        let send_drop = |sim: &mut Simulation, x: i32, y: i32, delay: f64| {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    if let Some(entity) = sim.board.get_entity_on_cell(x, y) {
                        if sim[entity].team != sim[pokemon].team {
                            entity.handle_special_damage(sim, drop_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                },
                delay,
            ));
        };
        for x in 0..BOARD_WIDTH {
            send_drop(sim, x, target_row, 100.0 * x as f64);
            send_drop(sim, BOARD_WIDTH - 1 - x, target_row, 100.0 * x as f64);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POWER_WASH, PowerWashStrategy);
}
