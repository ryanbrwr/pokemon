//! port of core/abilities/baneful-bunker.ts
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

pub struct BanefulBunkerStrategy;

impl AbilityStrategy for BanefulBunkerStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of baneful-bunker.ts:BanefulBunkerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let duration = 2000.0;
        status::trigger_protect(sim, pokemon, duration);
        let bunker_effect = OnAttackReceivedEffect::new(None, move |sim, args| {
            let attacker = args.attacker;
            if distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[attacker].position_x, sim[attacker].position_y) == 1 {
                let damage = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
                attacker.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), false, true);
                status::trigger_poison(sim, attacker, 3000.0, Some(pokemon));
            }
        });
        sim[pokemon].effects_set.add(bunker_effect.clone());
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                sim[pokemon].effects_set.delete(&bunker_effect);
            },
            duration,
        ));
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.set_target(sim, Some(pokemon));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BANEFUL_BUNKER, BanefulBunkerStrategy);
}
