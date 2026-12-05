//! port of core/abilities/acid-downpour.ts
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

pub struct AcidDownpourStrategy;

impl AbilityStrategy for AcidDownpourStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of acid-downpour.ts:AcidDownpourStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = 30.0;
        let base_projectiles = by_stars(&[20.0, 30.0, 45.0, 60.0, 75.0], sim[pokemon].stars, 75.0);
        let number_of_projectiles = base_projectiles * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 };
        let falling_time = 500.0;
        let time_step = js::round(1500.0 / number_of_projectiles);
        let mut i = 0.0;
        while i < number_of_projectiles {
            let x = sim.random_between(0.0, (BOARD_WIDTH - 1) as f64) as i32;
            let y = sim.random_between(0.0, (BOARD_HEIGHT - 1) as f64) as i32;
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    if let Some(value) = sim.board.get_entity_on_cell(x, y) {
                        if sim[value].team != sim[pokemon].team {
                            value.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), false, false);
                            status::trigger_poison_stacks(sim, value, 5000.0, Some(pokemon), 5.0);
                        }
                    }
                },
                i * time_step + falling_time,
            ));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ACID_DOWNPOUR, AcidDownpourStrategy);
}
