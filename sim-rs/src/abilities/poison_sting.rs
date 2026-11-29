//! port of core/abilities/poison-sting.ts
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

pub struct PoisonStingStrategy;

impl AbilityStrategy for PoisonStingStrategy {
    // port of poison-sting.ts:PoisonStingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut max_stacks = 3.0;
        if sim[pokemon].effects.has(EffectEnum::VENOMOUS) {
            max_stacks = 4.0;
        }
        if sim[pokemon].effects.has(EffectEnum::TOXIC) {
            max_stacks = 5.0;
        }
        let nb_stacks_to_apply = by_stars(&[2.0, 3.0, 4.0, 5.0], sim[pokemon].stars, 5.0);
        let current_stacks = sim[target].status.poison_stacks;
        let extra_damage = if current_stacks + nb_stacks_to_apply > max_stacks {
            (current_stacks + nb_stacks_to_apply - max_stacks) * by_stars(&[25.0, 50.0, 100.0, 150.0], sim[pokemon].stars, 150.0)
        } else {
            0.0
        };
        let mut i = 0.0;
        while i < nb_stacks_to_apply {
            status::trigger_poison(sim, target, 4000.0, Some(pokemon));
            i += 1.0;
        }
        if extra_damage > 0.0 {
            target.handle_special_damage(sim, extra_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POISON_STING, PoisonStingStrategy);
}
