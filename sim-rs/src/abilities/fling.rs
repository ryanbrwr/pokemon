//! port of core/abilities/fling.ts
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

pub struct FlingStrategy;

impl AbilityStrategy for FlingStrategy {
    // port of fling.ts:FlingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        if sim[pokemon].items.has(Item::BALL) {
            // When throwing the BALL, all enemies in between user and receiver take SPECIAL damage.
            let mut receiver: Option<Eid> = None;
            let mut max_distance = 0;
            let field_allies: Vec<Eid> = sim.board.entities().into_iter().filter(|p| {
                *p != pokemon && sim[*p].team == team && sim[*p].items.size() < 3 && !sim[*p].items.has(Item::BALL) && p.has_synergy(sim, Synergy::FIELD)
            }).collect();
            let mut furthest_field_ally: Option<Eid> = None;
            for ally in field_allies {
                let distance = distance_m(sim[ally].position_x, sim[ally].position_y, px, py);
                if distance > max_distance {
                    furthest_field_ally = Some(ally);
                    max_distance = distance;
                }
            }
            if furthest_field_ally.is_some() {
                receiver = furthest_field_ally;
            } else {
                let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|p| sim[*p].team != team).collect();
                let mut furthest_enemy: Option<Eid> = None;
                let mut max_distance = 0;
                for enemy in enemies {
                    let distance = distance_m(sim[enemy].position_x, sim[enemy].position_y, px, py);
                    if distance > max_distance {
                        furthest_enemy = Some(enemy);
                        max_distance = distance;
                    }
                }
                if furthest_enemy.is_some() {
                    receiver = furthest_enemy;
                }
            }
            if let Some(receiver) = receiver {
                let damage_factor = by_stars(&[0.3, 0.3, 0.3, 1.0], sim[pokemon].stars, 1.0);
                let damage = js::round(damage_factor * sim[pokemon].speed);
                board::effect_in_line(sim, pokemon, receiver, |sim, cell| {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                });
            }
        } else {
            // If not holding a BALL, jump in a corner of the board and get a new BALL instead
            let corner = sim.board.get_teleportation_cell(px, py, Some(team));
            if let Some(corner) = corner {
                pokemon.move_to(sim, corner.x, corner.y, false);
                sim[pokemon].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        pokemon.add_item(sim, Item::BALL, false);
                    },
                    100.0,
                ));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FLING, FlingStrategy);
}
