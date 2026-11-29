//! port of core/abilities/spacial-rend.ts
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

pub struct SpacialRendStrategy;

impl AbilityStrategy for SpacialRendStrategy {
    // port of spacial-rend.ts:SpacialRendStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let row_to_target = sim[target].position_y;
        let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|p| sim[*p].team != sim[pokemon].team && p.can_be_moved(sim)).collect();
        let n = enemies.len();
        for i in 0..n / 2 {
            enemies[i].to_moving_state(sim);
            enemies[n - 1 - i].to_moving_state(sim);
            let (a, b) = (enemies[i], enemies[n - 1 - i]);
            let (ax, ay, bx, by) = (sim[a].position_x, sim[a].position_y, sim[b].position_x, sim[b].position_y);
            board::swap_cells(sim, ax, ay, bx, by);
        }
        for x in 0..BOARD_WIDTH {
            if let Some(target_hit) = sim.board.get_entity_on_cell(x, row_to_target) {
                if sim[target_hit].team != sim[pokemon].team {
                    target_hit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPACIAL_REND, SpacialRendStrategy);
}
