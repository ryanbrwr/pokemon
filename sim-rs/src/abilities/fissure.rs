//! port of core/abilities/fissure.ts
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

pub struct FissureStrategy;

impl AbilityStrategy for FissureStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of fissure.ts:FissureStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let team = sim[pokemon].team;
        let mut enemies: Vec<Eid> = sim
            .board
            .get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|e| sim[*e].team != team && sim[*e].hp > 0.0)
            .collect();
        // Keep the search local unless the two-tile radius is empty.
        if enemies.is_empty() {
            enemies = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team && sim[*e].hp > 0.0).collect();
        }
        enemies.sort_by(|a, b| {
            let (ma, mb) = (a.can_be_moved(sim), b.can_be_moved(sim));
            if ma != mb {
                return if ma { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
            }
            (sim[*b].pp - sim[*a].pp).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let Some(&enemy) = enemies.first() else { return };
        // Resolve the impact after the projectile's 800 ms travel time.
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[enemy].hp <= 0.0 {
                    return;
                }
                let is_pulling = sim[enemy].range >= 2.0;
                let bw = crate::core::simulation::BOARD_WIDTH;
                let bh = crate::core::simulation::BOARD_HEIGHT;
                // Red's player board is vertically mirrored relative to the battle board.
                let blue_hole_index = (sim[enemy].position_y * bw + sim[enemy].position_x) as usize;
                let red_hole_index = ((bh - 1 - sim[enemy].position_y) * bw + sim[enemy].position_x) as usize;
                let max_depth = crate::data::data().config["synergies"]["SynergyConfigs"]["GROUND"]["maxDepth"].as_f64().unwrap_or(f64::NAN);
                let has_fully_dug_hole = sim.blue_player.and_then(|p| sim.players[p].ground_holes.get(blue_hole_index).copied()) == Some(max_depth)
                    || sim.red_player.and_then(|p| sim.players[p].ground_holes.get(red_hole_index).copied()) == Some(max_depth);
                if enemy.can_be_moved(sim) {
                    let (ex, ey) = (sim[enemy].position_x, sim[enemy].position_y);
                    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                    let orientation = if is_pulling {
                        board::orientation(sim, ex, ey, px, py, enemy, None)
                    } else {
                        board::orientation(sim, px, py, ex, ey, pokemon, None)
                    };
                    let place = sim.board.get_knock_back_place(ex, ey, orientation);
                    if let Some((x, y)) = place {
                        enemy.move_to(sim, x, y, false);
                    }
                }
                let d = damage * if has_fully_dug_hole { 2.0 } else { 1.0 };
                enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                status::trigger_locked(sim, enemy, 2000.0);
            },
            800.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FISSURE, FissureStrategy);
}
