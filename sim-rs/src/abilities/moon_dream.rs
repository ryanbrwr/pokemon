//! port of core/abilities/moon-dream.ts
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
use crate::utils::distance::distance_m;

pub struct MoonDreamStrategy;

impl AbilityStrategy for MoonDreamStrategy {
    // port of moon-dream.ts:MoonDreamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let duration = by_stars(&[3000.0, 6000.0, 9000.0, 18000.0], sim[pokemon].stars, 18000.0);
        let shield = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let count = 3;
        let mut allies: Vec<Eid> = sim.board.entities().into_iter().filter(|p| sim[*p].team == sim[pokemon].team && *p != pokemon).collect();
        let (tx, ty) = (sim[pokemon].target_x, sim[pokemon].target_y);
        allies.sort_by_key(|a| distance_m(sim[*a].position_x, sim[*a].position_y, tx, ty));
        for ally in allies.into_iter().take(count) {
            ally.add_shield(sim, shield, pokemon, 1.0, crit);
        }
        status::trigger_sleep(sim, target, duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MOON_DREAM, MoonDreamStrategy);
}
