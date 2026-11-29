//! port of core/abilities/super-heat.ts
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

pub struct SuperHeatStrategy;

impl AbilityStrategy for SuperHeatStrategy {
    // port of super-heat.ts:SuperHeatStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[4.0, 7.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        let duration = 1000.0;
        for i in 0..9 {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let s = &sim[pokemon].status;
                    if s.resurrecting || s.freeze || s.sleep {
                        return;
                    }
                    let cone_cells: Vec<Eid> = board::get_cells_in_front(sim, pokemon, target, 2).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != sim[pokemon].team).collect();
                    for enemy in cone_cells {
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        status::trigger_armor_reduction(sim, enemy, duration);
                    }
                },
                333.0 * i as f64,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SUPER_HEAT, SuperHeatStrategy);
}
