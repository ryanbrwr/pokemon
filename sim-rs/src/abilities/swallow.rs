//! port of core/abilities/swallow.ts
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

pub struct SwallowStrategy;

impl AbilityStrategy for SwallowStrategy {
    // port of swallow.ts:SwallowStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        // Store power and boosts its DEF and SPE_DEF by 1 up to 3 times.
        // If below 25% HP, swallow instead, restoring [20,SP]% of max HP per stack.
        // If over 3 stacks, spit up, dealing SPECIAL to the 3 cells in front
        sim[pokemon].count.swallow_count += 1.0;
        let ult = sim[pokemon].count.swallow_count;
        if sim[pokemon].hp < sim[pokemon].max_hp * 0.25 && ult > 0.0 {
            let arr = [0.0, 20.0, 40.0, 60.0];
            let v = if ult >= 0.0 && (ult as usize) < arr.len() && ult.fract() == 0.0 { arr[ult as usize] } else { 60.0 };
            let heal = (v * sim[pokemon].max_hp) / 100.0;
            pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
            sim[pokemon].count.swallow_count = 0.0;
        } else if ult >= 3.0 {
            let Some(target) = target else { return };
            let damage = by_stars(&[40.0, 80.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
            let cells = board::get_cells_in_front(sim, pokemon, target, 1);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
            sim[pokemon].count.swallow_count = 0.0;
        } else {
            pokemon.add_defense(sim, 3.0, pokemon, 0.0, false, false);
            pokemon.add_special_defense(sim, 3.0, pokemon, 0.0, false, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SWALLOW, SwallowStrategy);
}
