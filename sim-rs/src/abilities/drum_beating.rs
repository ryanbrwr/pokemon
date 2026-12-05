//! port of core/abilities/drum-beating.ts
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

pub struct DrumBeatingStrategy;

impl AbilityStrategy for DrumBeatingStrategy {
    // port of drum-beating.ts:DrumBeatingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let m = sim[pokemon].count.ult % 3.0;
        let v = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(entity) = sim.board.get_entity_on_cell(x, y) {
                    if m == 0.0 {
                        // give speed to the entire team
                        if sim[entity].team == sim[pokemon].team {
                            entity.add_speed(sim, v, pokemon, 0.0, false, false);
                        }
                    } else if m == 1.0 {
                        // give shield to the entire team
                        if sim[entity].team == sim[pokemon].team {
                            entity.add_shield(sim, v, pokemon, 1.0, crit);
                        }
                    } else if sim[entity].team != sim[pokemon].team {
                        // deal special damage to the opponent team
                        entity.handle_special_damage(sim, v, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRUM_BEATING, DrumBeatingStrategy);
}
