//! port of core/abilities/prismatic-laser.ts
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

pub struct PrismaticLaserStrategy;

impl AbilityStrategy for PrismaticLaserStrategy {
    // port of prismatic-laser.ts:PrismaticLaserStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let flip = sim[pokemon].team == Team::RED_TEAM;
        let (rows, columns) = (sim.board.rows, sim.board.columns);
        for dx in -1..=1 {
            // upstream reads target.positionX each iteration
            let x = sim[target].position_x + dx;
            if x < 0 || x >= columns {
                continue;
            }
            let mut y = if flip { 0 } else { rows - 1 };
            while if flip { y < rows } else { y >= 0 } {
                if let Some(e) = sim.board.get_entity_on_cell(x, y) {
                    if sim[e].team != sim[pokemon].team {
                        let damage = by_stars(&[30.0, 40.0, 50.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
                        e.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        // move the entity to the next cell in the direction of the laser
                        let new_y = y + if flip { -1 } else { 1 };
                        if new_y >= 0 && new_y < rows && sim.board.get_entity_on_cell(x, new_y).is_none() {
                            e.move_to(sim, x, new_y, true);
                        }
                    }
                }
                y += if flip { 1 } else { -1 };
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PRISMATIC_LASER, PrismaticLaserStrategy);
}
