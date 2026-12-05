//! port of core/abilities/forecast.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct ForecastStrategy;

impl AbilityStrategy for ForecastStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of forecast.ts:ForecastStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                let stars = sim[pokemon].stars;
                let shield = by_stars(&[10.0, 10.0, 10.0, 20.0], stars, 20.0);
                let attack = by_stars(&[4.0, 4.0, 4.0, 8.0], stars, 8.0);
                let pp = by_stars(&[8.0, 8.0, 8.0, 16.0], stars, 16.0);
                let def = by_stars(&[2.0, 2.0, 2.0, 4.0], stars, 4.0);
                if let Some(p) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team == sim[p].team {
                        p.add_shield(sim, shield, pokemon, 1.0, crit);
                        if sim[pokemon].name == Pkm::CASTFORM_SUN {
                            p.add_attack(sim, attack, pokemon, 1.0, crit, false);
                        }
                        if sim[pokemon].name == Pkm::CASTFORM_RAIN && p != pokemon {
                            p.add_pp(sim, pp, pokemon, 1.0, crit);
                        }
                        if sim[pokemon].name == Pkm::CASTFORM_HAIL {
                            p.add_defense(sim, def, pokemon, 1.0, crit, false);
                            p.add_special_defense(sim, def, pokemon, 1.0, crit, false);
                        }
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FORECAST, ForecastStrategy);
}
