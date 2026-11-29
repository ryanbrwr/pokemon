//! port of core/abilities/make-it-rain.ts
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

pub struct MakeItRainStrategy;

impl AbilityStrategy for MakeItRainStrategy {
    // port of make-it-rain.ts:MakeItRainStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let money = pokemon.player(sim).map(|p| sim.players[p].money).unwrap_or(0.0);
        let gold_damage = if money != 0.0 && !money.is_nan() { money } else { 0.0 };
        let base = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let gold_multiplier = by_stars(&[100.0, 100.0, 100.0, 300.0], sim[pokemon].stars, 300.0);
        let damage = base + js::floor(gold_damage * gold_multiplier / 100.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAKE_IT_RAIN, MakeItRainStrategy);
}
