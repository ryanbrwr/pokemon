//! port of core/abilities/wonder-room.ts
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

pub struct WonderRoomStrategy;

impl AbilityStrategy for WonderRoomStrategy {
    // port of wonder-room.ts:WonderRoomStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, true);
        for cell in cells {
            if let Some(enemy) = cell.value {
                if sim[enemy].team != sim[pokemon].team {
                    sim[enemy].effects.add(EffectEnum::WONDER_ROOM);
                    sim[enemy].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            sim[enemy].effects.delete(EffectEnum::WONDER_ROOM);
                        },
                        5000.0,
                    ));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WONDER_ROOM, WonderRoomStrategy);
}
