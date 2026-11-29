//! port of core/abilities/mind-blown.ts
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

pub struct MindBlownStrategy;

#[derive(Clone, Copy, PartialEq)]
enum Firework {
    Pink,
    Blue,
    Yellow,
    White,
}

impl AbilityStrategy for MindBlownStrategy {
    // port of mind-blown.ts:MindBlownStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        const FIREWORK_COLORS: [Firework; 4] = [Firework::Pink, Firework::Blue, Firework::Yellow, Firework::White];
        // `[3, 4, 5, 8][stars - 1] ?? 8 * (1 + ap / 100)` (the AP factor only applies to the fallback)
        let nb_fireworks = js::floor(by_stars(&[3.0, 4.0, 5.0, 8.0], sim[pokemon].stars, 8.0 * (1.0 + sim[pokemon].ap / 100.0)));
        let mut i = 0.0;
        while i < nb_fireworks {
            let color = sim.pick_random_in(&FIREWORK_COLORS).unwrap();
            let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|e| sim[*e].team != sim[pokemon].team).collect();
            let random_target = sim.pick_random_in(&enemies).unwrap_or(target);
            let x = if i == 0.0 { sim[target].position_x } else { sim[random_target].position_x };
            let y = if i == 0.0 { sim[target].position_y } else { sim[random_target].position_y };
            sim.set_timeout(1000.0 + 250.0 * i, move |sim| {
                if sim.finished {
                    return;
                }
                let cells_hit = sim.board.get_cells_in_radius(x, y, 2.0, true);
                for cell in cells_hit {
                    let Some(v) = cell.value else { continue };
                    match color {
                        Firework::Pink => {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, 20.0, AttackType::PHYSICAL, Some(pokemon), crit, false);
                                status::trigger_burn(sim, v, 5000.0, Some(pokemon));
                            }
                        }
                        Firework::Blue => {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, 20.0, AttackType::SPECIAL, Some(pokemon), crit, false);
                                status::trigger_fatigue(sim, v, 5000.0, Some(pokemon), false);
                            }
                        }
                        Firework::Yellow => {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, 20.0, AttackType::TRUE, Some(pokemon), crit, false);
                            }
                        }
                        Firework::White => {
                            if sim[v].team == sim[pokemon].team {
                                v.add_shield(sim, 20.0, pokemon, 0.0, crit);
                                status::clear_negative_status(sim, v, Some(pokemon));
                            }
                        }
                    }
                }
            });
            i += 1.0;
        }
        let half = sim[pokemon].max_hp / 2.0;
        pokemon.handle_special_damage(sim, half, AttackType::TRUE, Some(pokemon), false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MIND_BLOWN, MindBlownStrategy);
}
