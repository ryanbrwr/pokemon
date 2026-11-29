//! port of core/abilities/lunge.ts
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

pub struct LungeStrategy;

impl AbilityStrategy for LungeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of lunge.ts:LungeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let mut enemies_sorted_by_attack: Vec<Eid> = sim.board.entities().into_iter().filter(|e| sim[*e].team != team).collect();
        enemies_sorted_by_attack.sort_by(|a, b| {
            let d = sim[*b].atk - sim[*a].atk;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut cell_to_go: Option<board::Cell> = None;
        let mut enemy: Option<Eid> = None;
        let mut queue = enemies_sorted_by_attack.into_iter();
        while cell_to_go.is_none() {
            let Some(e) = queue.next() else { break };
            enemy = Some(e);
            cell_to_go = sim.board.get_adjacent_cells(sim[e].position_x, sim[e].position_y, false).into_iter().find(|c| c.value.is_none());
        }
        if let Some(c) = cell_to_go {
            pokemon.move_to(sim, c.x, c.y, false);
            if let Some(enemy) = enemy {
                let a = by_stars(&[3.0, 4.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
                enemy.add_attack(sim, -a, pokemon, 1.0, crit, false);
                let d = by_stars(&[30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
                enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LUNGE, LungeStrategy);
}
