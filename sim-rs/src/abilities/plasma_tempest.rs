//! port of core/abilities/plasma-tempest.ts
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
use crate::core::board::Cell;
use crate::core::simulation::{BOARD_HEIGHT, BOARD_WIDTH};

pub struct PlasmaTempestStrategy;


impl AbilityStrategy for PlasmaTempestStrategy {
    // port of plasma-tempest.ts:PlasmaTempestStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        // Make the Pokemon fly away
        pokemon.fly_away(sim, Some(false), None);
        let cmd = SimulationCommand::delayed(
            move |sim: &mut Simulation| {
                let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                let mut enemies = sim.board_get_closest_enemies(px, py, sim[target].team);
                enemies.truncate(3);
                for enemy in enemies {
                    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                    let (ex, ey) = (sim[enemy].position_x as f64, sim[enemy].position_y as f64);
                    let vx = ex - px as f64;
                    let vy = ey - py as f64;
                    let w = BOARD_WIDTH as f64;
                    let h = BOARD_HEIGHT as f64;
                    let steps_x = if vx > 0.0 { (w - 1.0 - ex) / vx } else if vx < 0.0 { -ex / vx } else { w + h };
                    let steps_y = if vy > 0.0 { (h - 1.0 - ey) / vy } else if vy < 0.0 { -ey / vy } else { w + h };
                    let steps = js::min(steps_x, steps_y);
                    let end_x = ex + vx * steps;
                    let end_y = ey + vy * steps;
                    let cells_between = sim.board.get_cells_between_f(px, py, end_x, end_y);
                    let mut reduced_damage = damage;
                    for cell in cells_between {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, reduced_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                reduced_damage = at_most(1.0, js::round(reduced_damage * 0.9)); // upstream max(1)(..) is an upper bound
                            }
                        }
                    }
                }
            },
            500.0,
        );
        sim[pokemon].commands.push(cmd);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PLASMA_TEMPEST, PlasmaTempestStrategy);
}
