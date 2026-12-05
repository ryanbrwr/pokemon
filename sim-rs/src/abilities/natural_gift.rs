//! port of core/abilities/natural-gift.ts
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

pub struct NaturalGiftStrategy;

impl AbilityStrategy for NaturalGiftStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of natural-gift.ts:NaturalGiftStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let team = sim[pokemon].team;
        let mut allies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team == team).collect();
        allies.sort_by(|a, b| {
            let d = sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let lowest_health_ally = allies.first().copied();
        let heal = by_stars(&[30.0, 60.0, 90.0, 150.0], sim[pokemon].stars, 150.0);
        if let Some(l) = lowest_health_ally {
            l.handle_heal(sim, heal, pokemon, 1.0, crit);
            let rune_protect_duration = by_stars(&[1000.0, 2000.0, 3000.0, 6000.0], sim[pokemon].stars, 6000.0);
            status::trigger_rune_protect(sim, l, rune_protect_duration, Some(pokemon)); // triggerSafeguard (renamed from runeProtect upstream)
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NATURAL_GIFT, NaturalGiftStrategy);
}
