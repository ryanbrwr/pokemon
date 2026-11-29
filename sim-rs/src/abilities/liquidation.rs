//! port of core/abilities/liquidation.ts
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

pub struct LiquidationStrategy;

impl AbilityStrategy for LiquidationStrategy {
    // port of liquidation.ts:LiquidationStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let def_reduction = by_stars(&[4.0, 8.0, 16.0, 32.0], sim[pokemon].stars, 32.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        target.add_defense(sim, -def_reduction, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LIQUIDATION, LiquidationStrategy);
}
