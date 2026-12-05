//! port of core/abilities/hydro-vortex.ts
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

pub struct HydroVortexStrategy;

impl AbilityStrategy for HydroVortexStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of hydro-vortex.ts:HydroVortexStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[15.0, 30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|v| sim[*v].team != team).collect();
        // average() of no enemy is NaN: every board lookup then misses (the ticks still exist)
        let center: Option<(i32, i32)> = if enemies.is_empty() {
            None
        } else {
            let n = enemies.len() as f64;
            let cx = js::round(enemies.iter().fold(0.0, |a, e| a + sim[*e].position_x as f64) / n) as i32;
            let cy = js::round(enemies.iter().fold(0.0, |a, e| a + sim[*e].position_y as f64) / n) as i32;
            Some((cx, cy))
        };
        for i in 1..6 {
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    if let Some(c) = center {
                        tick(sim, pokemon, c, damage, crit);
                    }
                },
                500.0 * i as f64,
            ));
        }
    }
}

// port of hydro-vortex.ts:tick
fn tick(sim: &mut Simulation, pokemon: Eid, (cx, cy): (i32, i32), damage: f64, crit: bool) {
    let damage_reduction_over_distance = 0.3;
    let mapping_attract_cell: [((i32, i32), Vec<(i32, i32)>); 9] = [
        ((cx, cy), vec![(cx - 1, cy - 1), (cx, cy - 1), (cx + 1, cy - 1), (cx - 1, cy), (cx + 1, cy), (cx - 1, cy + 1), (cx, cy + 1), (cx + 1, cy + 1)]),
        ((cx - 1, cy), vec![(cx - 2, cy)]),
        ((cx + 1, cy), vec![(cx + 2, cy)]),
        ((cx, cy - 1), vec![(cx, cy - 2)]),
        ((cx, cy + 1), vec![(cx, cy + 2)]),
        ((cx - 1, cy - 1), vec![(cx - 2, cy - 1), (cx - 2, cy - 2), (cx - 1, cy - 2)]),
        ((cx + 1, cy - 1), vec![(cx + 2, cy - 1), (cx + 2, cy - 2), (cx + 1, cy - 2)]),
        ((cx - 1, cy + 1), vec![(cx - 2, cy + 1), (cx - 2, cy + 2), (cx - 1, cy + 2)]),
        ((cx + 1, cy + 1), vec![(cx + 2, cy + 1), (cx + 2, cy + 2), (cx + 1, cy + 2)]),
    ];
    // attract enemies
    for ((dest_x, dest_y), from) in mapping_attract_cell.iter() {
        let team = sim[pokemon].team;
        let attracted_enemies: Vec<Eid> = from.iter().filter_map(|(x, y)| sim.board.get_entity_on_cell(*x, *y)).filter(|e| sim[*e].team != team).collect();
        if !attracted_enemies.is_empty() && sim.board.get_entity_on_cell(*dest_x, *dest_y).is_none() {
            let attracted_enemy = sim.pick_random_in(&attracted_enemies).unwrap();
            attracted_enemy.move_to(sim, *dest_x, *dest_y, true);
        }
    }
    let team = sim[pokemon].team;
    let hit: Vec<Eid> = sim.board.get_cells_in_radius(cx, cy, 2.0, true).into_iter().filter_map(|c| c.value).filter(|e| sim[*e].team != team).collect();
    for enemy in hit {
        let distance = distance_c(sim[enemy].position_x, sim[enemy].position_y, cx, cy) as f64;
        let d = at_least(1.0, damage * (1.0 - distance * damage_reduction_over_distance));
        enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYDRO_VORTEX, HydroVortexStrategy);
}
