//! port of core/abilities/steamroller.ts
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

pub struct SteamrollerStrategy;

impl AbilityStrategy for SteamrollerStrategy {
    // port of steamroller.ts:SteamrollerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = js::round(by_stars(&[0.4, 0.8, 1.5, 3.0], sim[pokemon].stars, 3.0) * sim[pokemon].speed);
        let farthest_coordinate = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let mut targets_hit: Vec<Eid> = vec![];
        if let Some(fc) = farthest_coordinate {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, fc.x, fc.y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                        targets_hit.push(v);
                    }
                }
            }
            pokemon.move_to(sim, fc.x, fc.y, false);
        }
        if targets_hit.is_empty() {
            if let Some(t) = target {
                targets_hit.push(t); // guarantee at least the target is hit
            }
        }
        for enemy in targets_hit {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            if sim.chance(0.5, Some(pokemon)) {
                status::trigger_flinch(sim, enemy, 3000.0, Some(pokemon));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STEAMROLLER, SteamrollerStrategy);
}
