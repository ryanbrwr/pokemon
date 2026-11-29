//! port of core/abilities/headbutt.ts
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

pub struct HeadbuttStrategy;

impl AbilityStrategy for HeadbuttStrategy {
    // port of headbutt.ts:HeadbuttStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        if sim[pokemon].passive == Passive::EISCUE_ICE_FACE {
            damage += sim[pokemon].shield;
            let s = sim[pokemon].shield;
            pokemon.add_shield(sim, -s, pokemon, 0.0, false);
        }
        if sim[target].shield > 0.0 {
            damage *= 2.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_flinch(sim, target, 5000.0, Some(pokemon));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HEADBUTT, HeadbuttStrategy);
}
