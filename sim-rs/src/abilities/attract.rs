//! port of core/abilities/attract.ts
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

pub struct AttractStrategy;

impl AbilityStrategy for AttractStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of attract.ts:AttractStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let nb_targets = by_stars(&[1.0, 2.0, 3.0, 5.0], sim[pokemon].stars, 5.0);
        let team = sim[pokemon].team;
        let candidates: Vec<Eid> = sim.board.entities().into_iter().filter(|v| sim[*v].team != team).collect();
        let targets = crate::utils::random::pick_n_random_in(&mut sim.rng, &candidates, nb_targets as usize);
        let charm_duration = 1000.0;
        for t in targets {
            status::trigger_charm(sim, t, charm_duration, Some(pokemon), true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ATTRACT, AttractStrategy);
}
