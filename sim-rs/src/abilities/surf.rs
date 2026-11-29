//! port of core/abilities/surf.ts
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

pub struct SurfStrategy;

impl AbilityStrategy for SurfStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of surf.ts:SurfStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let tier = sim[pokemon].stars;
        process_tier(sim, pokemon, target, crit, prevent, tier);
    }
}

// port of utils/number.ts:calcAngleDegrees
fn calc_angle_degrees(x: f64, y: f64) -> f64 {
    js::atan2(y, x) * 180.0 / std::f64::consts::PI
}

/// `(AbilityStrategies[Ability.SURF] as SurfStrategy).process(pokemon, board, target, crit, preventDefaultAnim, tierLevel)`
/// (simulation.ts tidal wave passes tidalWaveLevel). The cast log entry is the caller's job.
// port of surf.ts:SurfStrategy.process
pub fn process_tier(sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool, tier_level: f64) {
    default_process(sim, pokemon, target, crit, true);
    let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], tier_level, 160.0);
    let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
    let mut targets_hit: Vec<Eid> = vec![];
    if let Some(fc) = farthest_coordinate {
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, fc.x, fc.y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    if !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    // Push targets back 1 tile horizontally
                    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                    let surf_angle = calc_angle_degrees((fc.x - px) as f64, (fc.y - py) as f64);
                    let target_angle = calc_angle_degrees((sim[v].position_x - px) as f64, (sim[v].position_y - py) as f64);
                    let dx = (if surf_angle > 180.0 { -1 } else { 1 }) * (if target_angle < surf_angle { 1 } else { -1 });
                    let new_x = cell.x + dx;
                    if sim.board.is_on_board(new_x, cell.y) && sim.board.get_entity_on_cell(new_x, cell.y).is_none() {
                        v.move_to(sim, new_x, cell.y, true);
                        sim[v].cooldown = 500.0;
                    }
                }
            }
        }
        pokemon.move_to(sim, fc.x, fc.y, false);
    }
    if targets_hit.is_empty() {
        if let Some(fc) = farthest_coordinate {
            // ensure to at least hit the farthest target
            fc.target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SURF, SurfStrategy);
}
