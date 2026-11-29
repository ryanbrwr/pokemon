//! port of core/abilities/jaw-lock.ts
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

pub struct JawLockStrategy;

impl AbilityStrategy for JawLockStrategy {
    // port of jaw-lock.ts:JawLockStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let base_damage = js::round(sim[pokemon].atk * 1.25);
        let bonus_damage = by_stars(&[10.0, 15.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let total_damage = base_damage + bonus_damage;
        let heal = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        // Check if target is already locked (already bitten)
        let already_bitten = sim[target].effects.has(EffectEnum::JAW_LOCK);
        // Apply LOCKED status for 3 seconds
        status::trigger_locked(sim, target, 3000.0);
        sim[target].effects.add(EffectEnum::JAW_LOCK);
        target.handle_special_damage(sim, total_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        // If target was already bitten, heal the user
        if already_bitten {
            pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::JAW_LOCK, JawLockStrategy);
}
