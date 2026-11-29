//! port of core/abilities/fissure.ts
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

pub struct FissureStrategy;

impl AbilityStrategy for FissureStrategy {
    // port of fissure.ts:FissureStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let number_of_rifts = by_stars(&[2.0, 3.0, 4.0, 6.0], sim[pokemon].stars, 6.0);
        let damage = by_stars(&[25.0, 50.0, 75.0, 100.0], sim[pokemon].stars, 100.0);
        let mut i = 0.0;
        while i < number_of_rifts {
            let x = sim.random_between(0.0, (crate::core::simulation::BOARD_WIDTH - 1) as f64) as i32;
            let y = sim.random_between(0.0, (crate::core::simulation::BOARD_HEIGHT - 1) as f64) as i32;
            let mut cells = sim.board.get_adjacent_cells(x, y, false);
            cells.push(board::Cell { x, y, value: sim.board.get_entity_on_cell(x, y) });
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FISSURE, FissureStrategy);
}
