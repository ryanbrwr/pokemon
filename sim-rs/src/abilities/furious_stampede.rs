//! port of core/abilities/furious-stampede.ts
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

pub struct FuriousStampedeStrategy;

impl AbilityStrategy for FuriousStampedeStrategy {
    // port of furious-stampede.ts:FuriousStampedeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let base_tauros = by_stars(&[8.0, 12.0, 16.0, 20.0, 24.0], sim[pokemon].stars, 20.0);
        let damage = by_stars(&[20.0, 25.0, 40.0, 65.0, 100.0], sim[pokemon].stars, 100.0);
        let flinch_duration = 3000.0;
        let nb_tauros = js::round(base_tauros * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        let mut rows: Vec<i32> = vec![];
        let mut i = 0.0;
        while i < nb_tauros {
            rows.push(js::floor(sim.rng.next() * BOARD_HEIGHT as f64) as i32);
            i += 1.0;
        }
        for (i, &random_row) in rows.iter().enumerate() {
            for x in 0..BOARD_WIDTH {
                sim.commands.push(SimulationCommand::delayed(
                    move |sim| {
                        if let Some(enemy) = sim.board.get_entity_on_cell(x, random_row) {
                            if sim[enemy].team != sim[pokemon].team {
                                status::trigger_flinch(sim, enemy, flinch_duration, Some(pokemon));
                                enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), false, false);
                            }
                        }
                    },
                    1000.0 + i as f64 * 100.0 + x as f64 * 75.0,
                ));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FURIOUS_STAMPEDE, FuriousStampedeStrategy);
}
