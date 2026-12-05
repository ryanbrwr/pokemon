//! port of core/abilities/mind-bend.ts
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

pub struct MindBendStrategy;

impl AbilityStrategy for MindBendStrategy {
    // port of mind-bend.ts:MindBendStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        // Target is Possessed for 2 seconds. If Rune Protect or already possessed, takes 100 special damage instead.
        if sim[target].status.rune_protect || sim[target].status.possessed { // status.safeguard (renamed from runeProtect upstream)
            let dmg = by_stars(&[100.0, 100.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
            target.handle_special_damage(sim, dmg, AttackType::SPECIAL, Some(pokemon), crit, true);
        } else {
            let duration = js::round(by_stars(&[2000.0, 2000.0, 2000.0, 4000.0], sim[pokemon].stars, 4000.0) * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
            status::trigger_possessed(sim, target, duration, pokemon);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MIND_BEND, MindBendStrategy);
}
