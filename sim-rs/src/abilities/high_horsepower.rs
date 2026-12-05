//! port of core/abilities/high-horsepower.ts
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

pub struct HighHorsepowerStrategy;

impl AbilityStrategy for HighHorsepowerStrategy {
    // port of high-horsepower.ts:HighHorsepowerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let orientation = board::orientation(sim, px, py, tx, ty, pokemon, None);
        let destination = sim.board.get_knock_back_place(tx, ty, orientation);
        if let Some((x, y)) = destination {
            pokemon.move_to(sim, x, y, false);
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
                if adjacent_enemies.len() == 1 {
                    adjacent_enemies[0].handle_special_damage(sim, damage * 2.0, AttackType::SPECIAL, Some(pokemon), crit, true);
                } else if adjacent_enemies.len() > 1 {
                    for e in adjacent_enemies {
                        e.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            },
            300.0,
        ));
        sim[pokemon].cooldown = 300.0;
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HIGH_HORSEPOWER, HighHorsepowerStrategy);
}
