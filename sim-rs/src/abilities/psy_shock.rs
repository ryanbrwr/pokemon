//! port of core/abilities/psy-shock.ts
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

pub struct PsyShockStrategy;

impl AbilityStrategy for PsyShockStrategy {
    // port of psy-shock.ts:PsyShockStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let pp_burn = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0) * (1.0 + sim[pokemon].ap / 100.0);
        let pp_stolen = at_most(sim[target].pp, pp_burn);
        let extra_pp = pp_burn - pp_stolen;
        target.add_pp(sim, -pp_stolen, pokemon, 0.0, false);
        pokemon.add_shield(sim, pp_burn, pokemon, 0.0, false);
        if extra_pp > 0.0 {
            target.handle_special_damage(sim, extra_pp, AttackType::SPECIAL, Some(pokemon), crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYSHOCK, PsyShockStrategy);
}
