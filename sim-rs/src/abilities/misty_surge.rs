//! port of core/abilities/misty-surge.ts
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

pub struct MistySurgeStrategy;

impl AbilityStrategy for MistySurgeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of misty-surge.ts:MistySurgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let pp_gain = by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0);
        let hp_gain = by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(ally) = sim.board.get_entity_on_cell(x, y) {
                    if ally != pokemon && sim[pokemon].team == sim[ally].team && ally.has_synergy(sim, Synergy::FAIRY) {
                        ally.add_pp(sim, pp_gain, pokemon, 1.0, crit);
                        ally.handle_heal(sim, hp_gain, pokemon, 1.0, crit);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MISTY_SURGE, MistySurgeStrategy);
}
