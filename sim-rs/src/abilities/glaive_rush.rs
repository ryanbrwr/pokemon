//! port of core/abilities/glaive-rush.ts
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

pub struct GlaiveRushStrategy;

impl AbilityStrategy for GlaiveRushStrategy {
    // port of glaive-rush.ts:GlaiveRushStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[50.0, 100.0, 200.0, 400.0], sim[pokemon].stars, 400.0);
        status::trigger_armor_reduction(sim, pokemon, 6000.0);
        let bh = crate::core::simulation::BOARD_HEIGHT;
        let py = sim[pokemon].position_y;
        let destination_row = if sim[pokemon].team == Team::RED_TEAM {
            if py <= 1 { bh - 1 } else { 0 }
        } else if py >= bh - 2 {
            0
        } else {
            bh - 1
        };
        let destination = sim.board.get_closest_available_place(sim[pokemon].position_x, destination_row);
        let mut enemies_hit: Vec<Eid> = vec![];
        if let Some(d) = destination {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, d.x, d.y);
            pokemon.move_to(sim, d.x, d.y, false);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team && !enemies_hit.contains(&v) {
                        enemies_hit.push(v);
                    }
                }
            }
        }
        if enemies_hit.is_empty() {
            if let Some(t) = target {
                enemies_hit.push(t); // ensure to at least hit the target
            }
        }
        for enemy in enemies_hit {
            // upstream: enemy.status.triggerArmorReduction(6000, pokemon)
            crate::models::status::trigger_armor_reduction_on(sim, enemy, pokemon, 6000.0);
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GLAIVE_RUSH, GlaiveRushStrategy);
}
