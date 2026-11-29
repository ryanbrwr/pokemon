//! port of core/abilities/gravity.ts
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

pub struct GravityStrategy;

impl AbilityStrategy for GravityStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of gravity.ts:GravityStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let lock_duration = js::round(by_stars(&[2000.0, 2000.0, 2000.0, 5000.0], sim[pokemon].stars, 5000.0) * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(u) = sim.board.get_entity_on_cell(x, y) {
                    if sim[u].team != sim[pokemon].team {
                        status::trigger_locked(sim, u, lock_duration);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GRAVITY, GravityStrategy);
}
