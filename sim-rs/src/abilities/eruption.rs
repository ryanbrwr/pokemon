//! port of core/abilities/eruption.ts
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

pub struct EruptionStrategy;

impl AbilityStrategy for EruptionStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of eruption.ts:EruptionStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 50.0, 70.0, 90.0], sim[pokemon].stars, 90.0);
        let number_of_projectiles = by_stars(&[20.0, 30.0, 45.0, 60.0], sim[pokemon].stars, 60.0) as i32;
        for i in 0..number_of_projectiles {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let x = sim.random_between(0.0, (BOARD_WIDTH - 1) as f64) as i32;
                    let y = sim.random_between(0.0, (BOARD_HEIGHT - 1) as f64) as i32;
                    if let Some(value) = sim.board.get_entity_on_cell(x, y) {
                        if sim[value].team != sim[pokemon].team {
                            value.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            status::trigger_burn(sim, value, 5000.0, Some(pokemon));
                        }
                    }
                },
                i as f64 * 100.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ERUPTION, EruptionStrategy);
}
