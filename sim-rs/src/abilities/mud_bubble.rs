//! port of core/abilities/mud-bubble.ts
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

pub struct MudBubbleStrategy;

impl AbilityStrategy for MudBubbleStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of mud-bubble.ts:MudBubbleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let heal = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
        let speed = sim[pokemon].speed;
        pokemon.reset_cooldown(sim, 250.0, Some(speed));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MUD_BUBBLE, MudBubbleStrategy);
}
