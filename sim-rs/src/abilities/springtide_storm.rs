//! port of core/abilities/springtide-storm.ts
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

pub struct SpringtideStormStrategy;

impl AbilityStrategy for SpringtideStormStrategy {
    // port of springtide-storm.ts:SpringtideStormStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[45.0, 60.0, 75.0, 150.0], sim[pokemon].stars, 150.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_charm(sim, v, 2000.0, Some(pokemon), false);
                }
            }
        });
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPRINGTIDE_STORM, SpringtideStormStrategy);
}
