//! port of core/abilities/luster-purge.ts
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

pub struct LusterPurgeStrategy;

impl AbilityStrategy for LusterPurgeStrategy {
    // port of luster-purge.ts:LusterPurgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[v].position_x, sim[v].position_y) <= 4 {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    let d = by_stars(&[5.0, 5.0, 5.0, 10.0, 15.0], sim[pokemon].stars, 15.0);
                    v.add_special_defense(sim, -d, pokemon, 0.0, false, false);
                }
            }
        });
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                board::effect_in_line(sim, pokemon, target, |sim, cell| {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            let d = by_stars(&[5.0, 5.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
                            v.add_special_defense(sim, -d, pokemon, 0.0, false, false);
                        }
                    }
                });
            },
            crate::data::data().config["abilities"]["AbilityConfigs"]["LUSTER_PURGE"]["returnDelay"].as_f64().unwrap_or(f64::NAN),
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LUSTER_PURGE, LusterPurgeStrategy);
}
