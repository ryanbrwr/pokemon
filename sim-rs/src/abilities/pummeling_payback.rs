//! port of core/abilities/pummeling-payback.ts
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

pub struct PummelingPaybackStrategy;

impl AbilityStrategy for PummelingPaybackStrategy {
    // port of pummeling-payback.ts:PummelingPaybackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        // Heal the pokemon by a fixed amount
        let heal_amount = by_stars(&[20.0, 30.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        // Calculate total damage based on base damage and attack bonus
        let base_damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let ad_bonus = 1.25 * sim[pokemon].atk;
        let total_damage = base_damage + ad_bonus;
        target.handle_special_damage(sim, total_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.handle_heal(sim, heal_amount, pokemon, 1.0, crit);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PUMMELING_PAYBACK, PummelingPaybackStrategy);
}
