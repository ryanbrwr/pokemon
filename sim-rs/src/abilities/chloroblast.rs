//! port of core/abilities/chloroblast.ts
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

pub struct ChloroblastStrategy;

impl AbilityStrategy for ChloroblastStrategy {
    // port of chloroblast.ts:ChloroblastStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[50.0, 100.0, 200.0, 400.0], sim[pokemon].stars, 400.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
            let d = 0.5 * sim[pokemon].max_hp;
            pokemon.handle_special_damage(sim, d, AttackType::TRUE, Some(pokemon), false, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CHLOROBLAST, ChloroblastStrategy);
}
