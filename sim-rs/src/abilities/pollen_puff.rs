//! port of core/abilities/pollen-puff.ts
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

pub struct PollenPuffStrategy;

impl AbilityStrategy for PollenPuffStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of pollen-puff.ts:PollenPuffStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let team = sim[pokemon].team;
        let mut allies: Vec<Eid> = sim.board.entities().into_iter().filter(|v| sim[*v].team == team).collect();
        allies.sort_by(|a, b| sim[*a].hp.partial_cmp(&sim[*b].hp).unwrap_or(std::cmp::Ordering::Equal));
        if let Some(lowest) = allies.first().copied() {
            let heal = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
            lowest.handle_heal(sim, heal, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POLLEN_PUFF, PollenPuffStrategy);
}
