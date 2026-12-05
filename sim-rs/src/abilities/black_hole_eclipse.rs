//! port of core/abilities/black-hole-eclipse.ts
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

pub struct BlackHoleEclipseStrategy;

impl AbilityStrategy for BlackHoleEclipseStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of black-hole-eclipse.ts:BlackHoleEclipseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[40.0, 70.0, 100.0, 130.0, 200.0], sim[pokemon].stars, 200.0);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team).collect();
        if enemies.is_empty() {
            // center = { x: NaN, y: NaN }: getCellsInRadius(NaN, NaN) yields no cell
            return;
        }
        let n = enemies.len() as f64;
        let cx = js::round(enemies.iter().fold(0.0, |a, e| a + sim[*e].position_x as f64) / n) as i32;
        let cy = js::round(enemies.iter().fold(0.0, |a, e| a + sim[*e].position_y as f64) / n) as i32;
        let hit: Vec<Eid> = sim.board.get_cells_in_radius(cx, cy, 2.0, true).into_iter().filter_map(|c| c.value).filter(|e| sim[*e].team != team).collect();
        for enemy in hit {
            enemy.to_moving_state(sim);
            if enemy.can_be_moved(sim) {
                sim[enemy].cooldown = 1200.0;
                sim[enemy].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        let (x, y) = match sim.board.get_safe_place_away_from(cx, cy, None, None) {
                            Some(c) => (c.x, c.y),
                            None => (sim[enemy].position_x, sim[enemy].position_y),
                        };
                        enemy.move_to(sim, x, y, true);
                    },
                    1000.0,
                ));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BLACK_HOLE_ECLIPSE, BlackHoleEclipseStrategy);
}
