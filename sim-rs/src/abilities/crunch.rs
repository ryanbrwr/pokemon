//! port of core/abilities/crunch.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;

pub struct CrunchStrategy;

impl AbilityStrategy for CrunchStrategy {
    // port of crunch.ts:CrunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        let r = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if r.death {
            let heal = js::ceil(0.5 * sim[target].max_hp);
            pokemon.handle_heal(sim, heal, pokemon, 0.0, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CRUNCH, CrunchStrategy);
}
