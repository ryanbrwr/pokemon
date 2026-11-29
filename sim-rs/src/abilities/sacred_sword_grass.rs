//! port of core/abilities/sacred-sword-grass.ts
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

pub struct SacredSwordGrassStrategy;

impl AbilityStrategy for SacredSwordGrassStrategy {
    // port of sacred-sword-grass.ts:SacredSwordGrassStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let team = sim[pokemon].team;
        let nb_remaining_allies = sim.board.entities().into_iter().filter(|p| sim[*p].team == team).count() as f64;
        let base_dmg = by_stars(&[40.0, 60.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let per_ally_dmg = by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        let damage = base_dmg + per_ally_dmg * nb_remaining_allies;
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SACRED_SWORD_GRASS, SacredSwordGrassStrategy);
}
