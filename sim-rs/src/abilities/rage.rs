//! port of core/abilities/rage.ts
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

pub struct RageStrategy;

impl AbilityStrategy for RageStrategy {
    // port of rage.ts:RageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let rage_duration = 3000.0;
        status::trigger_rage(sim, pokemon, rage_duration);
        let missing_hp = sim[pokemon].max_hp - sim[pokemon].hp;
        let atk_boost = sim[pokemon].base_atk * by_stars(&[10.0, 10.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0) / 100.0 * js::floor(missing_hp / (sim[pokemon].max_hp / 10.0));
        pokemon.add_attack(sim, atk_boost, pokemon, 1.0, crit, false);
        pokemon.reset_cooldown(sim, 1000.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RAGE, RageStrategy);
}
