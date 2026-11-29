//! port of core/abilities/x-scissor.ts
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

pub struct XScissorStrategy;

impl AbilityStrategy for XScissorStrategy {
    // port of x-scissor.ts:XScissorStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 60.0], sim[pokemon].stars, 60.0);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true); // twice
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::X_SCISSOR, XScissorStrategy);
}
