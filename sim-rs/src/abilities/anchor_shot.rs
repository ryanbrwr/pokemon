//! port of core/abilities/anchor-shot.ts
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

pub struct AnchorShotStrategy;

impl AbilityStrategy for AnchorShotStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of anchor-shot.ts:AnchorShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let Some(farthest_target) = pokemon_state::get_farthest_target(sim, pokemon, None) else { return };
        default_process(sim, pokemon, Some(farthest_target), crit, true);
        let adjacent_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let mut empty_cells_around: Vec<(i32, i32)> = adjacent_cells.into_iter().filter(|v| v.value.is_none()).map(|v| (v.x, v.y)).collect();
        sim.shuffle_array(&mut empty_cells_around);
        if let Some(&(dx, dy)) = empty_cells_around.first() {
            farthest_target.move_to(sim, dx, dy, true);
            farthest_target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            let c = sim[farthest_target].cooldown;
            sim[farthest_target].cooldown = at_least(750.0, c);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ANCHOR_SHOT, AnchorShotStrategy);
}
