//! port of core/abilities/thunder.ts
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

pub struct ThunderStrategy;

impl AbilityStrategy for ThunderStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of thunder.ts:ThunderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team != team).collect();
        let targets = crate::utils::random::pick_n_random_in(&mut sim.rng, &enemies, 3);
        for (index, tg) in targets.into_iter().enumerate() {
            sim[tg].commands.push(SimulationCommand::delayed(
                move |sim| {
                    if sim.chance(0.3, Some(pokemon)) {
                        status::trigger_paralysis(sim, tg, 3000.0, Some(pokemon), false);
                    }
                    tg.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                index as f64 * 500.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::THUNDER, ThunderStrategy);
}
