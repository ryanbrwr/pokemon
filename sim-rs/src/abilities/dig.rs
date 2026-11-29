//! port of core/abilities/dig.ts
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

pub struct DigStrategy;

impl AbilityStrategy for DigStrategy {
    // port of dig.ts:DigStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let mut targets_hit: Vec<Eid> = vec![];
        if let Some(fc) = farthest_coordinate {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, fc.x, fc.y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                }
            }
            pokemon.move_to(sim, fc.x, fc.y, false);
        }
        if targets_hit.is_empty() {
            let Some(target) = target else { return };
            targets_hit.push(target); // guarantee at least the target is hit
        }
        for enemy in targets_hit {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DIG, DigStrategy);
}
