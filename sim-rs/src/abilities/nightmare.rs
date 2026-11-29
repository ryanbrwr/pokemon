//! port of core/abilities/nightmare.ts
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

pub struct NightmareStrategy;

impl AbilityStrategy for NightmareStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of nightmare.ts:NightmareStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let duration = by_stars(&[2000.0, 4000.0, 6000.0, 10000.0], sim[pokemon].stars, 10000.0);
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(enemy) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[enemy].team {
                        let s = &sim[enemy].status;
                        if s.curse_fate || s.curse_torment || s.curse_vulnerability || s.curse_weakness {
                            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                        status::trigger_fatigue(sim, enemy, duration, Some(pokemon), false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NIGHTMARE, NightmareStrategy);
}
