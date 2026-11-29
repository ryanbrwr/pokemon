//! port of core/abilities/zap-cannon.ts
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

pub struct ZapCannonStrategy;

impl AbilityStrategy for ZapCannonStrategy {
    // port of zap-cannon.ts:ZapCannonStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let duration = by_stars(&[1000.0, 2000.0, 4000.0, 8000.0], sim[pokemon].stars, 8000.0);
        status::trigger_armor_reduction(sim, target, duration);
        status::trigger_paralysis(sim, target, duration, Some(pokemon), false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ZAP_CANNON, ZapCannonStrategy);
}
