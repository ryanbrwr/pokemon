//! port of core/abilities/horn-drill.ts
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

pub struct HornDrillStrategy;

impl AbilityStrategy for HornDrillStrategy {
    // port of horn-drill.ts:HornDrillStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_factor = by_stars(&[3.0, 4.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
        let mut damage = sim[pokemon].atk * damage_factor;
        let execute_chance = 0.3 * (1.0 + at_least(0.0, (sim[pokemon].atk - sim[target].atk) / sim[target].atk));
        if sim.chance(execute_chance, Some(pokemon)) {
            damage = 9999.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HORN_DRILL, HornDrillStrategy);
}
