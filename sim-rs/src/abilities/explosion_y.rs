//! port of core/abilities/explosion-y.ts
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

pub struct ExplosionYStrategy;

impl AbilityStrategy for ExplosionYStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of explosion-y.ts:ExplosionYStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let most_surrounded = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team);
        if let Some((mx, my)) = most_surrounded {
            pokemon.skydive_to(sim, mx, my);
            // DelayedCommand(500) that only broadcasts: keep it in pokemon.commands
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim| {}, 500.0));
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let cells = sim.board.get_adjacent_cells(mx, my, false);
                    sim[pokemon].status.skydiving = false; // allow retaliation damage
                    let damage = by_stars(&[40.0, 60.0, 80.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        }
                    }
                },
                1000.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::EXPLOSION_Y, ExplosionYStrategy);
}
