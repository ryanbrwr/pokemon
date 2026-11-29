//! port of core/abilities/dragon-tail.ts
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

pub struct DragonTailStrategy;

impl AbilityStrategy for DragonTailStrategy {
    // port of dragon-tail.ts:DragonTailStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 150.0], sim[pokemon].stars, 150.0);
        let defense_buff = by_stars(&[2.0, 4.0, 6.0, 10.0], sim[pokemon].stars, 10.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.add_defense(sim, defense_buff, pokemon, 1.0, crit, false);
        pokemon.add_special_defense(sim, defense_buff, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAGON_TAIL, DragonTailStrategy);
}
