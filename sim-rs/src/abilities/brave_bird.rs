//! port of core/abilities/brave-bird.ts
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

pub struct BraveBirdStrategy;

impl AbilityStrategy for BraveBirdStrategy {
    // port of brave-bird.ts:BraveBirdStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 60.0, 90.0, 180.0], sim[pokemon].stars, 180.0);
        let fly_away_cell = pokemon.fly_away(sim, Some(false), None);
        if let Some(f) = fly_away_cell {
            let adjacent_empty_cells: Vec<board::Cell> = sim.board.get_adjacent_cells(f.x, f.y, false).into_iter().filter(|v| v.value.is_none()).collect();
            if let Some(cell) = adjacent_empty_cells.first().copied() {
                let Some(target) = target else { return };
                target.move_to(sim, cell.x, cell.y, true);
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BRAVE_BIRD, BraveBirdStrategy);
}
