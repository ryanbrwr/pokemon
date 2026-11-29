//! port of core/abilities/detect.ts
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

pub struct DetectStrategy;

impl AbilityStrategy for DetectStrategy {
    // port of detect.ts:DetectStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let adjacent_allies: Vec<Eid> = sim.board.get_adjacent_cells(px, py, false).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team == team).collect();
        let nb_enemies_detected = sim.board.get_cells_in_range(px, py, 2.0, false).into_iter().filter(|c| c.value.map(|v| sim[v].team != team).unwrap_or(false)).count() as f64;
        let protect_duration = js::round(by_stars(&[500.0, 600.0, 800.0, 1000.0], sim[pokemon].stars, 1000.0) * nb_enemies_detected * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        for ally in adjacent_allies {
            status::trigger_protect(sim, ally, protect_duration);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DETECT, DetectStrategy);
}
