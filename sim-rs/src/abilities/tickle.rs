//! port of core/abilities/tickle.ts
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

pub struct TickleStrategy;

impl AbilityStrategy for TickleStrategy {
    // port of tickle.ts:TickleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let attack_lost = 3.0;
        let def_lost = 3.0;
        let nb_max_enemies_hit = by_stars(&[1.0, 2.0, 3.0, 5.0], sim[pokemon].stars, 5.0) as usize;
        let closest_enemies = sim.board_get_closest_enemies(sim[pokemon].position_x, sim[pokemon].position_y, sim[target].team);
        for enemy in closest_enemies.into_iter().take(nb_max_enemies_hit) {
            enemy.add_attack(sim, -attack_lost, pokemon, 1.0, crit, false);
            enemy.add_defense(sim, -def_lost, pokemon, 1.0, crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TICKLE, TickleStrategy);
}
