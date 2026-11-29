//! port of core/abilities/bulldoze.ts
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

pub struct BulldozeStrategy;

impl AbilityStrategy for BulldozeStrategy {
    // port of bulldoze.ts:BulldozeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[25.0, 45.0, 85.0, 160.0], sim[pokemon].stars, 160.0);
        let speed_reduction = 10.0;
        let adjacents_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in adjacents_cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let (px, py, vx, vy) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[v].position_x, sim[v].position_y);
                    let orientation = board::orientation(sim, px, py, vx, vy, pokemon, None);
                    let destination = sim.board.get_knock_back_place(vx, vy, orientation);
                    if let Some((dx, dy)) = destination {
                        v.move_to(sim, dx, dy, true);
                        v.reset_cooldown(sim, 500.0, None);
                    }
                    v.add_speed(sim, -speed_reduction, pokemon, 0.0, false, false);
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BULLDOZE, BulldozeStrategy);
}
