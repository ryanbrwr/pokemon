//! port of core/abilities/slack-off.ts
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

pub struct SlackOffStrategy;

impl AbilityStrategy for SlackOffStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of slack-off.ts:SlackOffStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        status::clear_negative_status(sim, pokemon, Some(pokemon));
        let heal_factor = by_stars(&[0.3, 0.3, 0.3, 0.6], sim[pokemon].stars, 0.6);
        let heal = sim[pokemon].max_hp * heal_factor;
        pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
        status::trigger_sleep(sim, pokemon, 3000.0);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SLACK_OFF, SlackOffStrategy);
}
