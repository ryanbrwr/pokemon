//! port of core/abilities/magical-leaf.ts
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

pub struct MagicalLeafStrategy;

impl AbilityStrategy for MagicalLeafStrategy {
    // port of magical-leaf.ts:MagicalLeafStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let farthest_target = pokemon_state::get_farthest_target(sim, pokemon, None).or(target);
        default_process(sim, pokemon, farthest_target, crit, prevent);
        let Some(farthest_target) = farthest_target else { return };
        let mut targets_hit: Vec<Eid> = vec![];
        let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, sim[farthest_target].position_x, sim[farthest_target].position_y);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && !targets_hit.contains(&v) {
                    targets_hit.push(v);
                }
            }
        }
        if targets_hit.is_empty() {
            if let Some(t) = target {
                targets_hit.push(t);
            }
        }
        for enemy in targets_hit {
            status::trigger_armor_reduction(sim, enemy, 3000.0);
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGICAL_LEAF, MagicalLeafStrategy);
}
