//! port of core/abilities/water-shuriken.ts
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

pub struct WaterShurikenStrategy;

impl AbilityStrategy for WaterShurikenStrategy {
    // port of water-shuriken.ts:WaterShurikenStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        use crate::utils::orientation::{orientation_array_index, ORIENTATION_ARRAY};
        let damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let o = board::orientation(sim, px, py, tx, ty, pokemon, Some(target));
        sim[pokemon].orientation = o;
        let idx = orientation_array_index(o);
        let orientations = [o, ORIENTATION_ARRAY[(idx + 1) % 8], ORIENTATION_ARRAY[(idx + 7) % 8]];
        for orientation in orientations {
            board::effect_in_orientation(sim, pokemon, Err(orientation), None, |sim, cell| {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            });
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WATER_SHURIKEN, WaterShurikenStrategy);
}
