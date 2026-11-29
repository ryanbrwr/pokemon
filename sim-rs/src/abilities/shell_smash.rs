//! port of core/abilities/shell-smash.ts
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

pub struct ShellSmashStrategy;

impl AbilityStrategy for ShellSmashStrategy {
    // port of shell-smash.ts:ShellSmashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        pokemon.add_ability_power(sim, 20.0, pokemon, 0.0, false, false);
        pokemon.add_attack(sim, 2.0, pokemon, 0.0, false, false);
        pokemon.add_speed(sim, 20.0, pokemon, 0.0, false, false);
        pokemon.add_defense(sim, -2.0, pokemon, 0.0, false, false);
        pokemon.add_special_defense(sim, -2.0, pokemon, 0.0, false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHELL_SMASH, ShellSmashStrategy);
}
