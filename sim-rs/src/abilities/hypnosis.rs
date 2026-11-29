//! port of core/abilities/hypnosis.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use crate::effects::{Effect, HookKind, OnAttackReceivedEffect, OnDamageReceivedArgs, OnDamageReceivedEffect, Origin};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct HypnosisStrategy;

impl AbilityStrategy for HypnosisStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of hypnosis.ts:HypnosisStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None).or(target);
        default_process(sim, pokemon, farthest_target, crit, prevent);
        if let Some(f) = farthest_target {
            let flat_duration = by_stars(&[1000.0, 1750.0, 3000.0, 6000.0], sim[pokemon].stars, 1000.0);
            let duration_with_ap = flat_duration * (2.0 + sim[pokemon].ap / 100.0);
            let crit_scaling_factor = 0.5;
            let duration = js::round(duration_with_ap * if crit { 1.0 + (sim[pokemon].crit_power - 1.0) * crit_scaling_factor } else { 1.0 });
            status::trigger_sleep(sim, f, duration);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYPNOSIS, HypnosisStrategy);
}
