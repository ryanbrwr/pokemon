//! port of core/abilities/sandsear-storm.ts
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

pub struct SandsearStormStrategy;

impl AbilityStrategy for SandsearStormStrategy {
    // port of sandsear-storm.ts:SandsearStormStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[45.0, 60.0, 75.0, 150.0], sim[pokemon].stars, 150.0);
        let burn_duration = by_stars(&[2000.0, 2000.0, 2000.0, 5000.0], sim[pokemon].stars, 5000.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_burn(sim, v, burn_duration, Some(pokemon));
                }
            }
        });
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SANDSEAR_STORM, SandsearStormStrategy);
}
