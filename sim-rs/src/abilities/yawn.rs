//! port of core/abilities/yawn.ts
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

pub struct YawnStrategy;

impl AbilityStrategy for YawnStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of yawn.ts:YawnStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let opponents: Vec<Eid> = sim.board.entities().into_iter().filter(|e| sim[*e].team != team && sim[*e].target_entity_id == Some(pokemon)).collect();
        for opponent in opponents {
            status::trigger_fatigue(sim, opponent, 3000.0, Some(pokemon), false);
            opponent.add_ability_power(sim, -20.0, pokemon, 0.0, false, false);
        }
        let shield = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        pokemon.reset_cooldown(sim, 1000.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::YAWN, YawnStrategy);
}
