//! port of core/abilities/arm-thrust.ts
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

pub struct ArmThrustStrategy;

impl AbilityStrategy for ArmThrustStrategy {
    // port of arm-thrust.ts:ArmThrustStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        // Deal 2 to 5 hits (luck based increasing with AP) each dealing [100,100,200,400]% of the user's ATK as physical damage.
        // Each hit has the same individual crit chance.
        let damage_factor = by_stars(&[1.0, 1.0, 2.0, 4.0], sim[pokemon].stars, 4.0);
        let damage = sim[pokemon].atk * damage_factor;
        let r = sim.rng.next();
        let nb_hits = js::clamp(js::floor(2.0 + r * 4.0 * (1.0 + sim[pokemon].luck / 100.0)), 2.0, 5.0);
        let mut i = 0.0;
        while i < nb_hits {
            let c = sim.chance(sim[pokemon].crit_chance / 100.0, Some(pokemon));
            target.handle_special_damage(sim, damage, AttackType::PHYSICAL, Some(pokemon), c, true);
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ARM_THRUST, ArmThrustStrategy);
}
