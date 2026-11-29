//! port of core/abilities/acrobatics.ts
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

pub struct AcrobaticsStrategy;

impl AbilityStrategy for AcrobaticsStrategy {
    // port of acrobatics.ts:AcrobaticsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let travel_distance = 4 - sim[pokemon].items.size() as i32;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let mut candidates: Vec<board::Cell> = sim.board.get_cells_in_radius(sim[pokemon].target_x, sim[pokemon].target_y, sim[pokemon].range, false).into_iter().filter(|c| c.value.is_none()).collect();
        candidates.sort_by_key(|c| (travel_distance - distance_m(c.x, c.y, px, py)).abs());
        if let Some(destination) = candidates.first().copied() {
            pokemon.move_to(sim, destination.x, destination.y, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ACROBATICS, AcrobaticsStrategy);
}
