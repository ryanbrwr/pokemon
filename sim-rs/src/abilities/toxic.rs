//! port of core/abilities/toxic.ts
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

pub struct ToxicStrategy;

impl AbilityStrategy for ToxicStrategy {
    // port of toxic.ts:ToxicStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let flat_duration = by_stars(&[1500.0, 3000.0, 4500.0, 9000.0], sim[pokemon].stars, 9000.0);
        let duration_with_ap = flat_duration * (2.0 + sim[pokemon].ap / 100.0);
        let crit_scaling_factor = 0.5;
        let duration = js::round(duration_with_ap * (if crit { 1.0 + (sim[pokemon].crit_power - 1.0) * crit_scaling_factor } else { 1.0 }));
        let count = by_stars(&[1.0, 2.0, 3.0, 4.0], sim[pokemon].stars, 4.0) as usize;
        let closest_enemies = sim.board_get_closest_enemies(sim[pokemon].position_x, sim[pokemon].position_y, sim[target].team);
        for i in 0..count {
            if let Some(&enemy) = closest_enemies.get(i) {
                status::trigger_poison(sim, enemy, duration, Some(pokemon));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TOXIC, ToxicStrategy);
}
