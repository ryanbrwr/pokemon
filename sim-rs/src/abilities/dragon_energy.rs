//! port of core/abilities/dragon-energy.ts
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

pub struct DragonEnergyStrategy;

impl AbilityStrategy for DragonEnergyStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of dragon-energy.ts:DragonEnergyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let Some(target) = pokemon_state::get_nearest_target_at_sight(sim, pokemon).map(|t| t.target) else { return };
        default_process(sim, pokemon, Some(target), crit, prevent);
        let damage_multiplier = by_stars(&[1.0, 1.0, 1.0, 1.5], sim[pokemon].stars, 1.5);
        let dmg = sim[pokemon].hp * damage_multiplier;
        target.handle_special_damage(sim, dmg, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAGON_ENERGY, DragonEnergyStrategy);
}
