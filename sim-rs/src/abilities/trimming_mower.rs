//! port of core/abilities/trimming-mower.ts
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

pub struct TrimmingMowerStrategy;

impl AbilityStrategy for TrimmingMowerStrategy {
    // port of trimming-mower.ts:TrimmingMowerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let heal_amount = by_stars(&[30.0, 45.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let dash_destinations: Vec<_> = sim.board.get_cells_in_range(px, py, 2.0, false).into_iter().filter(|c| c.value.is_none()).collect();
        let mut best_destination = (px, py);
        let mut max_enemies_hit = 0;
        for cell in dash_destinations {
            let enemies_hit = sim
                .board
                .get_adjacent_cells(cell.x, cell.y, false)
                .into_iter()
                .filter(|c| c.value.map(|v| sim[v].team != sim[pokemon].team).unwrap_or(false))
                .count();
            if enemies_hit > max_enemies_hit {
                max_enemies_hit = enemies_hit;
                best_destination = (cell.x, cell.y);
            }
        }
        if px != best_destination.0 || py != best_destination.1 {
            pokemon.move_to(sim, best_destination.0, best_destination.1, false);
        }
        let healing_result = pokemon.handle_heal(sim, heal_amount, pokemon, 1.0, crit);
        if healing_result.overheal != 0.0 && !healing_result.overheal.is_nan() {
            pokemon.add_shield(sim, healing_result.overheal, pokemon, 0.0, false);
        }
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let adjacent_enemies: Vec<Eid> = sim
                    .board
                    .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
                    .into_iter()
                    .filter_map(|c| c.value)
                    .filter(|v| sim[*v].team != sim[pokemon].team)
                    .collect();
                for enemy in adjacent_enemies {
                    enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            300.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TRIMMING_MOWER, TrimmingMowerStrategy);
}
