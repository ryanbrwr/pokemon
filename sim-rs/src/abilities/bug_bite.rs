//! port of core/abilities/bug-bite.ts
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

pub struct BugBiteStrategy;

impl AbilityStrategy for BugBiteStrategy {
    // port of bug-bite.ts:BugBiteStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let berry_stolen = sim[target].items.values().into_iter().find(|i| BERRIES.contains(i));
        if let Some(berry) = berry_stolen {
            pokemon.eat_berry(sim, berry, Some(target), false, 0.0, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BUG_BITE, BugBiteStrategy);
}
