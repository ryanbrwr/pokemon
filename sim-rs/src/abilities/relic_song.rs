//! port of core/abilities/relic-song.ts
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

pub struct RelicSongStrategy;

impl AbilityStrategy for RelicSongStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of relic-song.ts:RelicSongStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        if sim[pokemon].count.ult % 3.0 == 0.0 {
            let flat_duration = by_stars(&[1000.0, 1000.0, 1000.0, 2500.0], sim[pokemon].stars, 2500.0);
            let duration_with_ap = flat_duration * (2.0 + sim[pokemon].ap / 100.0);
            let crit_scaling_factor = 0.5;
            let sleep_duration = js::round(duration_with_ap * if crit { 1.0 + (sim[pokemon].crit_power - 1.0) * crit_scaling_factor } else { 1.0 });
            for y in 0..sim.board.rows {
                for x in 0..sim.board.columns {
                    if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                        if sim[pokemon].team != sim[tg].team {
                            status::trigger_sleep(sim, tg, sleep_duration);
                        }
                    }
                }
            }
        } else {
            for y in 0..sim.board.rows {
                for x in 0..sim.board.columns {
                    if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                        if sim[pokemon].team == sim[tg].team {
                            let s = by_stars(&[10.0, 10.0, 10.0, 25.0], sim[pokemon].stars, 25.0);
                            tg.add_shield(sim, s, pokemon, 1.0, crit);
                        }
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RELIC_SONG, RelicSongStrategy);
}
