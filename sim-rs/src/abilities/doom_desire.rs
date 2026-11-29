//! port of core/abilities/doom-desire.ts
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

pub struct DoomDesireStrategy;

impl AbilityStrategy for DoomDesireStrategy {
    // port of doom-desire.ts:DoomDesireStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                match target {
                    Some(t) if sim[t].hp > 0.0 => {
                        let damage = by_stars(&[100.0, 125.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
                        t.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                    _ => {
                        sim[pokemon].pp = sim[pokemon].max_pp; // cast again immediately if target is dead
                    }
                }
            },
            2000.0,
        ));
        pokemon.reset_cooldown(sim, 200.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DOOM_DESIRE, DoomDesireStrategy);
}
