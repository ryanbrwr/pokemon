//! port of core/abilities/tail-whip.ts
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

pub struct TailWhipStrategy;

impl AbilityStrategy for TailWhipStrategy {
    // port of tail-whip.ts:TailWhipStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let def_loss = -by_stars(&[20.0, 30.0, 40.0, 50.0], sim[pokemon].stars, 50.0) / 100.0 * sim[target].def;
        target.add_defense(sim, def_loss, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TAIL_WHIP, TailWhipStrategy);
}
