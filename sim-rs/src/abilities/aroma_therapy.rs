//! port of core/abilities/aroma-therapy.ts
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

pub struct AromatherapyStrategy;

impl AbilityStrategy for AromatherapyStrategy {
    // port of aroma-therapy.ts:AromatherapyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let heal = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team == sim[pokemon].team {
                    status::clear_negative_status(sim, v, Some(pokemon));
                    v.handle_heal(sim, heal, pokemon, 1.0, crit);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AROMATHERAPY, AromatherapyStrategy);
}
