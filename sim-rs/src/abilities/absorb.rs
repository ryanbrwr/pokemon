//! port of core/abilities/absorb.ts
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

pub struct AbsorbStrategy;

impl AbilityStrategy for AbsorbStrategy {
    // port of absorb.ts:AbsorbStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, true);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team == sim[pokemon].team {
                    v.handle_heal(sim, damage * 0.1, pokemon, 1.0, crit);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ABSORB, AbsorbStrategy);
}
