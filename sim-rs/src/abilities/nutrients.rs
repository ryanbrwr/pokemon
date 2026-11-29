//! port of core/abilities/nutrients.ts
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

pub struct NutrientsStrategy;

impl AbilityStrategy for NutrientsStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of nutrients.ts:NutrientsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let heal = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let mut allies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team == sim[pokemon].team).collect();
        allies.sort_by(|a, b| {
            let d = sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        if let Some(&lowest) = allies.first() {
            lowest.handle_heal(sim, heal, pokemon, 1.0, crit);
            let b = by_stars(&[1.0, 2.0, 3.0, 6.0], sim[pokemon].stars, 6.0);
            lowest.add_defense(sim, b, pokemon, 1.0, crit, false);
            lowest.add_special_defense(sim, b, pokemon, 1.0, crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NUTRIENTS, NutrientsStrategy);
}
