//! port of core/abilities/hail.ts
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

pub struct HailStrategy;

impl AbilityStrategy for HailStrategy {
    // port of hail.ts:HailStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[50.0, 50.0, 50.0, 80.0], sim[pokemon].stars, 80.0);
        let number_of_projectiles = by_stars(&[8.0, 15.0, 30.0, 45.0], sim[pokemon].stars, 45.0) as i32;
        for _ in 0..number_of_projectiles {
            let x = sim.random_between(0.0, (BOARD_WIDTH - 1) as f64) as i32;
            let y = if sim[target].position_y >= 3 { sim.random_between(3.0, (BOARD_HEIGHT - 1) as f64) } else { sim.random_between(0.0, 3.0) } as i32;
            if let Some(enemy_hit) = sim.board.get_entity_on_cell(x, y) {
                if sim[enemy_hit].team != sim[pokemon].team {
                    enemy_hit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if !sim[enemy_hit].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS) {
                        sim[enemy_hit].effects.add(EffectEnum::HAIL);
                        let duration = crate::data::data().config["effects"]["EffectConfigs"]["HAIL"]["durationSeconds"].as_f64().unwrap_or(f64::NAN) * 1000.0;
                        status::trigger_freeze(sim, enemy_hit, duration, Some(pokemon));
                    }
                }
            }
            board::add_board_effect(sim, x, y, EffectEnum::HAIL);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HAIL, HailStrategy);
}
