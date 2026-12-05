//! port of core/abilities/bite.ts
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

pub struct BiteStrategy;

impl AbilityStrategy for BiteStrategy {
    // port of bite.ts:BiteStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[3.0, 4.0, 5.0, 6.0, 10.0], sim[pokemon].stars, 10.0);
        let damage = js::ceil(damage_multiplier * sim[pokemon].atk);
        let heal_factor = 0.5;
        let taken_damage = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, false).taken_damage;
        pokemon.handle_heal(sim, js::ceil(heal_factor * taken_damage), pokemon, 1.0, crit);
        if taken_damage > 0.0 {
            status::trigger_flinch(sim, target, 5000.0, Some(pokemon));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BITE, BiteStrategy);
}
