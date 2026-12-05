//! port of core/abilities/petal-blizzard.ts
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

pub struct PetalBlizzardStrategy;

impl AbilityStrategy for PetalBlizzardStrategy {
    // port of petal-blizzard.ts:PetalBlizzardStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let d = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
                    v.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        pokemon.add_ability_power(sim, 10.0, pokemon, 0.0, false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PETAL_BLIZZARD, PetalBlizzardStrategy);
}
