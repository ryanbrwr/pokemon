//! port of core/abilities/bounce.ts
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

pub struct BounceStrategy;

impl AbilityStrategy for BounceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of bounce.ts:BounceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let nb_bounces = by_stars(&[1.0, 2.0, 3.0, 4.0], sim[pokemon].stars, 4.0) as i32;
        for i in 0..nb_bounces {
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    let destination = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
                    if let Some(destination) = destination {
                        if sim[pokemon].max_hp > 0.0 {
                            pokemon.move_to(sim, destination.x, destination.y, false);
                            let adjacent_cells = sim.board.get_adjacent_cells(destination.x, destination.y, false);
                            for cell in adjacent_cells {
                                if let Some(v) = cell.value {
                                    if sim[v].team != sim[pokemon].team {
                                        let damage = by_stars(&[15.0, 20.0, 25.0, 30.0], sim[pokemon].stars, 30.0);
                                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                    }
                                }
                            }
                        }
                    }
                },
                i as f64 * 500.0,
            );
            sim[pokemon].commands.push(cmd);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BOUNCE, BounceStrategy);
}
