//! port of core/abilities/bared-fangs.ts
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

pub struct BaredFangsStrategy;

impl AbilityStrategy for BaredFangsStrategy {
    // port of bared-fangs.ts:BaredFangsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[1.2, 1.4, 1.6, 3.2], sim[pokemon].stars, 3.2);
        let damage = js::round(sim[pokemon].atk * damage_multiplier);
        let speed_steal = 10.0;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if !sim[target].items.has(Item::TWIST_BAND) {
            target.add_speed(sim, -speed_steal, pokemon, 1.0, crit, false);
            pokemon.add_speed(sim, speed_steal, pokemon, 1.0, crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BARED_FANGS, BaredFangsStrategy);
}
