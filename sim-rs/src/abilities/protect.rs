//! port of core/abilities/protect.ts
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

pub struct ProtectStrategy;

impl AbilityStrategy for ProtectStrategy {
    // port of protect.ts:ProtectStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let flat_duration = by_stars(&[500.0, 1500.0, 2500.0, 4000.0], sim[pokemon].stars, 4000.0);
        let duration_with_ap = flat_duration * (2.0 + sim[pokemon].ap / 100.0);
        let crit_scaling_factor = 0.5;
        let duration = js::round(duration_with_ap * (if crit { 1.0 + (sim[pokemon].crit_power - 1.0) * crit_scaling_factor } else { 1.0 }));
        status::trigger_protect(sim, pokemon, duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PROTECT, ProtectStrategy);
}
