//! port of core/abilities/leaf-blade.ts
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

pub struct LeafBladeStrategy;

impl AbilityStrategy for LeafBladeStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of leaf-blade.ts:LeafBladeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, _crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, true, prevent);
        let Some(target) = target else { return };
        let damage = js::round(sim[pokemon].atk * by_stars(&[100.0, 125.0, 150.0, 250.0], sim[pokemon].stars, 250.0) / 100.0);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), true, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LEAF_BLADE, LeafBladeStrategy);
}
