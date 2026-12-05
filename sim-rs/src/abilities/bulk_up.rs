//! port of core/abilities/bulk-up.ts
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

pub struct BulkUpStrategy;

impl AbilityStrategy for BulkUpStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of bulk-up.ts:BulkUpStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        // Increase base Attack and base Defense by [50,50,50,100]%
        let boost_percent = by_stars(&[0.5, 0.5, 0.5, 1.0, 2.0], sim[pokemon].stars, 2.0);
        let atk_boost = js::ceil(boost_percent * sim[pokemon].base_atk);
        let def_boost = js::ceil(boost_percent * sim[pokemon].base_def);
        pokemon.add_attack(sim, atk_boost, pokemon, 1.0, crit, false);
        pokemon.add_defense(sim, def_boost, pokemon, 1.0, crit, false);
        pokemon.reset_cooldown(sim, 300.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BULK_UP, BulkUpStrategy);
}
