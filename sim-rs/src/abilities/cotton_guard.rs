//! port of core/abilities/cotton-guard.ts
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

pub struct CottonGuardStrategy;

impl AbilityStrategy for CottonGuardStrategy {
    // port of cotton-guard.ts:CottonGuardStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let cells = board::get_cells_in_front(sim, pokemon, target, 1);
        let shield = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        pokemon.add_defense(sim, 3.0, pokemon, 1.0, crit, false);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::COTTON_BALL);
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && !sim[v].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS) {
                    let duration = crate::data::data().config["effects"]["EffectConfigs"]["COTTON_BALL"]["durationSeconds"].as_f64().unwrap_or(f64::NAN) * 1000.0;
                    status::trigger_sleep(sim, v, duration);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::COTTON_GUARD, CottonGuardStrategy);
}
