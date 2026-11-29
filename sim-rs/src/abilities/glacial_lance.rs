//! port of core/abilities/glacial-lance.ts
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

pub struct GlacialLanceStrategy;

impl AbilityStrategy for GlacialLanceStrategy {
    // port of glacial-lance.ts:GlacialLanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let corner = sim.board.get_teleportation_cell(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team));
        if let Some(c) = corner {
            pokemon.move_to(sim, c.x, c.y, false);
        }
        let delay = if corner.is_some() { js::round(500.0 / crate::core::move_speed::get_move_speed(sim, pokemon)) } else { 0.0 };
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let damage = by_stars(&[3.0, 3.0, 3.0, 6.0], sim[pokemon].stars, 6.0) * sim[pokemon].atk;
                let Some(farthest_target) = pokemon_state::get_farthest_target(sim, pokemon, None).or(target) else { return };
                let mut target_hit = farthest_target;
                let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[farthest_target].position_x, sim[farthest_target].position_y);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            target_hit = v;
                            break;
                        }
                    }
                }
                sim[pokemon].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        target_hit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        let cells = sim.board.get_adjacent_cells(sim[target_hit].position_x, sim[target_hit].position_y, false);
                        for cell in cells {
                            if let Some(v) = cell.value {
                                if sim[v].team != sim[pokemon].team {
                                    v.handle_special_damage(sim, damage * 0.5, AttackType::SPECIAL, Some(pokemon), crit, true);
                                }
                            }
                        }
                    },
                    500.0,
                ));
            },
            delay,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GLACIAL_LANCE, GlacialLanceStrategy);
}
