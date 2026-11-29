//! port of core/abilities/fickle-beam.ts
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

pub struct FickleBeamStrategy;

impl AbilityStrategy for FickleBeamStrategy {
    // port of fickle-beam.ts:FickleBeamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[20.0, 30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let team = sim[pokemon].team;
        let mut highest_speed_enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team != team).collect();
        highest_speed_enemies.sort_by(|a, b| {
            let d = sim[*b].speed - sim[*a].speed;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut number_of_beam = 0usize;
        for _ in 0..5 {
            if sim.chance(0.5, Some(pokemon)) {
                number_of_beam += 1;
            }
        }
        for i in 0..number_of_beam {
            if highest_speed_enemies.is_empty() {
                continue;
            }
            let enemy = highest_speed_enemies[i % highest_speed_enemies.len()];
            status::trigger_paralysis(sim, enemy, 2000.0, Some(pokemon), false);
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FICKLE_BEAM, FickleBeamStrategy);
}
