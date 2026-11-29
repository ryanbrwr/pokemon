//! port of core/abilities/roar-of-time.ts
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

pub struct RoarOfTimeStrategy;

impl AbilityStrategy for RoarOfTimeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of roar-of-time.ts:RoarOfTimeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let speed_buff = by_stars(&[10.0, 15.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let team = sim[pokemon].team;
        let candidates: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team == team && !sim[*c].status.resurrection).collect();
        let strongest = crate::core::unit_score::get_strongest_unit(sim, &candidates);
        if let Some(strongest) = strongest {
            status::add_resurrection(sim, strongest);
            strongest.add_speed(sim, speed_buff, pokemon, 1.0, crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROAR_OF_TIME, RoarOfTimeStrategy);
}
