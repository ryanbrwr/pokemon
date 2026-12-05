//! port of core/abilities/plasma-fist.ts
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

pub struct PlasmaFistStrategy;

impl AbilityStrategy for PlasmaFistStrategy {
    // port of plasma-fist.ts:PlasmaFistStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[60.0, 90.0, 120.0, 180.0, 360.0], sim[pokemon].stars, 360.0);
        let taken_damage = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true).taken_damage;
        if taken_damage > 0.0 {
            pokemon.handle_heal(sim, js::round(taken_damage * 0.3), pokemon, 0.0, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PLASMA_FIST, PlasmaFistStrategy);
}
