//! port of core/abilities/aurora-veil.ts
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

pub struct AuroraVeilStrategy;

impl AbilityStrategy for AuroraVeilStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of aurora-veil.ts:AuroraVeilStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let rune_protect_duration = 1000.0;
        let shield = by_stars(&[5.0, 10.0, 20.0, 50.0], sim[pokemon].stars, 50.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team == sim[tg].team {
                        tg.add_shield(sim, shield, pokemon, 1.0, crit);
                        status::trigger_rune_protect(sim, tg, rune_protect_duration, Some(pokemon));
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AURORA_VEIL, AuroraVeilStrategy);
}
