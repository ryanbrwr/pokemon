//! port of core/abilities/scale-shot.ts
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

pub struct ScaleShotStrategy;

impl AbilityStrategy for ScaleShotStrategy {
    // port of scale-shot.ts:ScaleShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        status::trigger_armor_reduction(sim, pokemon, 2000.0);
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let adjacent_cells = [(px, py - 1), (px, py + 1), (px - 1, py), (px + 1, py), (px - 1, py - 1), (px + 1, py - 1), (px - 1, py + 1), (px + 1, py + 1)];
        let mut scale_positions: Vec<(i32, i32, f64)> = vec![];
        let mut inc = 0.0;
        for (x, y) in adjacent_cells {
            let delay = 2000.0 + inc;
            scale_positions.push((x, y, delay));
            inc += 100.0;
            let entity_on_cell = sim.board.get_entity_on_cell(x, y);
            if let Some(e) = entity_on_cell {
                if sim[e].team != sim[pokemon].team {
                    status::trigger_armor_reduction(sim, e, 2000.0);
                    let charge_damage = by_stars(&[40.0, 40.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
                    e.handle_special_damage(sim, charge_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        for (x, y, delay) in scale_positions {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let s = &sim[pokemon].status;
                    if s.freeze || s.sleep || s.resurrecting {
                        return;
                    }
                    let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None);
                    if let Some(f) = farthest_target {
                        let cells_between = sim.board.get_cells_between(x, y, sim[f].position_x, sim[f].position_y);
                        for cell in cells_between {
                            if let Some(v) = cell.value {
                                if sim[v].team != sim[pokemon].team {
                                    let main_dmg = by_stars(&[10.0, 15.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
                                    let splash_dmg = by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
                                    v.handle_special_damage(sim, if v == f { main_dmg } else { splash_dmg }, AttackType::SPECIAL, Some(pokemon), crit, true);
                                }
                            }
                        }
                    }
                },
                delay,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SCALE_SHOT, ScaleShotStrategy);
}
