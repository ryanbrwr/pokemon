//! port of core/abilities/hyperspace-fury.ts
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

pub struct HyperspaceFuryStrategy;

impl AbilityStrategy for HyperspaceFuryStrategy {
    // port of hyperspace-fury.ts:HyperspaceFuryStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let nb_hits = js::round(by_stars(&[1.0, 2.0, 3.0, 4.0, 8.0], sim[pokemon].stars, 8.0) * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        let mut i = 0.0;
        while i < nb_hits {
            target.add_defense(sim, -1.0, pokemon, 0.0, false, false);
            target.add_special_defense(sim, -1.0, pokemon, 0.0, false, false);
            target.handle_special_damage(sim, 15.0, AttackType::SPECIAL, Some(pokemon), false, false);
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYPERSPACE_FURY, HyperspaceFuryStrategy);
}
