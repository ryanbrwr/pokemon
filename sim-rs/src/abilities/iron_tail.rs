//! port of core/abilities/iron-tail.ts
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

pub struct IronTailStrategy;

impl AbilityStrategy for IronTailStrategy {
    // port of iron-tail.ts:IronTailStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = js::round(by_stars(&[1.0, 1.0, 2.0, 4.0], sim[pokemon].stars, 4.0) * sim[pokemon].def);
        let cells_hit = board::get_cells_in_front(sim, pokemon, target, 1);
        for cell in cells_hit {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let (px, py, vx, vy) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[v].position_x, sim[v].position_y);
                    let orientation = board::orientation(sim, px, py, vx, vy, pokemon, None);
                    let destination = sim.board.get_knock_back_place(vx, vy, orientation);
                    if let Some((x, y)) = destination {
                        v.move_to(sim, x, y, true);
                        sim[v].cooldown = 500.0;
                    }
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::IRON_TAIL, IronTailStrategy);
}
