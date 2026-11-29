//! port of core/abilities/song-of-desire.ts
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

pub struct SongOfDesireStrategy;

impl AbilityStrategy for SongOfDesireStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of song-of-desire.ts:SongOfDesireStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let mut rank: Vec<Eid> = vec![];
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team {
                        rank.push(tg);
                    }
                }
            }
        }
        rank.sort_by(|a, b| {
            let v = if sim[*a].team == Team::BLUE_TEAM { sim[*a].position_y - sim[*b].position_y } else { sim[*b].position_y - sim[*a].position_y };
            v.cmp(&0)
        });
        let duration = 3000.0;
        let count = by_stars(&[1.0, 1.0, 2.0, 3.0], sim[pokemon].stars, 3.0) as usize;
        for i in 0..count {
            if let Some(tc) = rank.get(i).copied() {
                status::trigger_charm(sim, tc, duration, Some(pokemon), false);
                tc.add_attack(sim, -3.0, pokemon, 1.0, crit, false);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SONG_OF_DESIRE, SongOfDesireStrategy);
}
