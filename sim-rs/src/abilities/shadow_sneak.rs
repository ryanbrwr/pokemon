//! port of core/abilities/shadow-sneak.ts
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

pub struct ShadowSneakStrategy;

impl AbilityStrategy for ShadowSneakStrategy {
    // port of shadow-sneak.ts:ShadowSneakStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let damage_type = if sim[target].status.silence { AttackType::TRUE } else { AttackType::SPECIAL };
        target.handle_special_damage(sim, damage, damage_type, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_SNEAK, ShadowSneakStrategy);
}
