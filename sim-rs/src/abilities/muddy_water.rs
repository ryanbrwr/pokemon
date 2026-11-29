//! port of core/abilities/muddy-water.ts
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

pub struct MuddyWaterStrategy;

impl AbilityStrategy for MuddyWaterStrategy {
    // port of muddy-water.ts:MuddyWaterStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let cells = board::get_cells_in_front(sim, pokemon, target, 1);
        let damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_armor_reduction(sim, v, 4000.0);
                    status::trigger_wound(sim, v, 4000.0, Some(pokemon));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MUDDY_WATER, MuddyWaterStrategy);
}
