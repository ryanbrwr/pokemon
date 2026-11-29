//! port of core/abilities/powder.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{at_most, by_stars};
use std::cmp::Ordering;

pub struct PowderStrategy;

fn js_cmp(d: f64) -> Ordering {
    if d < 0.0 {
        Ordering::Less
    } else if d > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl AbilityStrategy for PowderStrategy {
    // port of powder.ts:PowderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let speed_factor = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
        let damage = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
        let team = sim[pokemon].team;
        let mut enemies: Vec<Eid> = sim
            .board
            .get_cells_in_range(sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].range, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team != team)
            .collect();
        enemies.sort_by(|a, b| js_cmp(sim[*b].speed - sim[*a].speed));
        let enemy_with_highest_speed = enemies.first().copied().or(target);
        if let Some(e) = enemy_with_highest_speed {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[e].position_x, sim[e].position_y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        let speed_nerf = at_most(
                            sim[v].speed,
                            speed_factor * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 },
                        );
                        v.add_speed(sim, -speed_nerf, pokemon, 0.0, false, false);
                        sim[v].commands.push(SimulationCommand::delayed(
                            move |sim| {
                                v.add_speed(sim, speed_nerf, pokemon, 0.0, false, false);
                            },
                            5000.0,
                        ));
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POWDER, PowderStrategy);
}
