//! port of core/abilities/psystrike.ts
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

pub struct PsystrikeStrategy;

impl AbilityStrategy for PsystrikeStrategy {
    // port of psystrike.ts:PsystrikeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        let Some(furthest_target) = pokemon_state::get_farthest_target(sim, pokemon, None).or(target) else { return };
        let mut targets_hit: Vec<Eid> = vec![];
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[furthest_target].position_x, sim[furthest_target].position_y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                    targets_hit.push(v);
                }
            }
        }
        if targets_hit.is_empty() {
            targets_hit.push(furthest_target);
        }
        for enemy in targets_hit {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            let tc = sim.board.get_teleportation_cell(sim[enemy].position_x, sim[enemy].position_y, Some(sim[enemy].team));
            if let Some(c) = tc {
                enemy.move_to(sim, c.x, c.y, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYSTRIKE, PsystrikeStrategy);
}
