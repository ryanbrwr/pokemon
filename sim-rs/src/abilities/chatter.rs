//! port of core/abilities/chatter.ts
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

pub struct ChatterStrategy;

impl AbilityStrategy for ChatterStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of chatter.ts:ChatterStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let confusion_chance = 0.5;
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 3.0, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if sim.chance(confusion_chance, Some(pokemon)) {
                        status::trigger_confusion(sim, v, 1000.0, Some(pokemon), false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CHATTER, ChatterStrategy);
}
