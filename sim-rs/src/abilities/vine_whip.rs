//! port of core/abilities/vine-whip.ts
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

pub struct VineWhipStrategy;

impl AbilityStrategy for VineWhipStrategy {
    // port of vine-whip.ts:VineWhipStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let tteam = sim[target].team;
        let mut list: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[target].position_x, sim[target].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|e| sim[*e].team == tteam)
            .collect();
        list.push(target);
        for enemy in list {
            status::trigger_paralysis(sim, enemy, 3000.0, Some(pokemon), false);
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::VINE_WHIP, VineWhipStrategy);
}
