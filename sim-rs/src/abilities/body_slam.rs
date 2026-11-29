//! port of core/abilities/body-slam.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct BodySlamStrategy;

impl AbilityStrategy for BodySlamStrategy {
    // port of body-slam.ts:BodySlamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[0.3, 0.3, 0.5, 0.8], sim[pokemon].stars, 0.8);
        let damage = js::round(damage_multiplier * sim[pokemon].max_hp * (1.0 + sim[pokemon].ap / 100.0));
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BODY_SLAM, BodySlamStrategy);
}
