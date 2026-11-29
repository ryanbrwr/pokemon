//! port of core/abilities/whirlpool.ts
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

pub struct WhirlpoolStrategy;

impl AbilityStrategy for WhirlpoolStrategy {
    // port of whirlpool.ts:WhirlpoolStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None).or(target);
        default_process(sim, pokemon, farthest_target, crit, prevent);
        let Some(farthest_target) = farthest_target else { return };
        let mut targets_hit: Vec<Eid> = vec![];
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[farthest_target].position_x, sim[farthest_target].position_y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    targets_hit.push(v);
                    break; // only first enemy in the line is hit
                }
            }
        }
        if targets_hit.is_empty() {
            if let Some(t) = target {
                targets_hit.push(t);
            }
        }
        for enemy in targets_hit {
            let multiplier = by_stars(&[1.0, 1.0, 1.0, 2.0], sim[pokemon].stars, 2.0);
            for _ in 0..4 {
                let d = sim[pokemon].atk * multiplier;
                enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WHIRLPOOL, WhirlpoolStrategy);
}
