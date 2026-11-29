//! port of core/abilities/tea-time.ts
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

pub struct TeaTimeStrategy;

impl AbilityStrategy for TeaTimeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of tea-time.ts:TeaTimeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let heal = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team == sim[tg].team {
                        tg.handle_heal(sim, heal, pokemon, 1.0, crit);
                        let berry = sim[tg].items.values().into_iter().find(|item| BERRIES.contains(item));
                        if let Some(berry) = berry {
                            tg.eat_berry(sim, berry, None, false, 0.0, false);
                        }
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TEA_TIME, TeaTimeStrategy);
}
