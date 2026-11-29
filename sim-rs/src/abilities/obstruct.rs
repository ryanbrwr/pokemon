//! port of core/abilities/obstruct.ts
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

pub struct ObstructStrategy;

impl AbilityStrategy for ObstructStrategy {
    // port of obstruct.ts:ObstructStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let flat_duration = by_stars(&[500.0, 750.0, 1000.0, 2000.0], sim[pokemon].stars, 2000.0);
        let duration_with_ap = flat_duration * (2.0 + sim[pokemon].ap / 100.0);
        let crit_scaling_factor = 0.5;
        let duration = js::round(duration_with_ap * if crit { 1.0 + (sim[pokemon].crit_power - 1.0) * crit_scaling_factor } else { 1.0 });
        status::trigger_protect(sim, pokemon, duration);
        sim[pokemon].effects.add(EffectEnum::OBSTRUCT);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                sim[pokemon].effects.delete(EffectEnum::OBSTRUCT);
            },
            duration,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OBSTRUCT, ObstructStrategy);
}
