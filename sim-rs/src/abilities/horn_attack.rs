//! port of core/abilities/horn-attack.ts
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

pub struct HornAttackStrategy;

impl AbilityStrategy for HornAttackStrategy {
    // port of horn-attack.ts:HornAttackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[3.0, 4.0, 5.0, 10.0], sim[pokemon].stars, 10.0) * sim[pokemon].atk;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_armor_reduction(sim, target, 8000.0);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HORN_ATTACK, HornAttackStrategy);
}
