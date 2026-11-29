//! port of core/abilities/magnet-rise.ts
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

pub struct MagnetRiseStrategy;

impl AbilityStrategy for MagnetRiseStrategy {
    // port of magnet-rise.ts:MagnetRiseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let nb_allies_buffed = by_stars(&[2.0, 4.0, 6.0, 8.0], sim[pokemon].stars, 8.0) as usize;
        let team = sim[pokemon].team;
        let mut allies: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == team)
            .collect();
        allies.sort_by(|a, b| sim[*a].hp.partial_cmp(&sim[*b].hp).unwrap_or(std::cmp::Ordering::Equal));
        allies.truncate(nb_allies_buffed);
        allies.push(pokemon);
        for ally in allies {
            status::trigger_protect(sim, ally, 2000.0);
            let dodge = by_stars(&[0.1, 0.1, 0.1, 0.2], sim[pokemon].stars, 0.2);
            ally.add_dodge_chance(sim, dodge, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGNET_RISE, MagnetRiseStrategy);
}
