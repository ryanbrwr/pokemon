//! port of core/abilities/thunderous-kick.ts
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

pub struct ThunderousKickStrategy;

impl AbilityStrategy for ThunderousKickStrategy {
    // port of thunderous-kick.ts:ThunderousKickStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let defense_debuff = 10.0;

        let mut is_blocked = !target.can_be_moved(sim);
        let mut farthest_reached: (i32, i32) = (sim[target].position_x, sim[target].position_y);
        let mut enemies_hit: Vec<Eid> = vec![target];
        board::effect_in_orientation(sim, pokemon, Ok(target), None, |sim, cell| {
            if is_blocked {
                return;
            }
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team && v != target {
                    if !enemies_hit.contains(&v) {
                        enemies_hit.push(v);
                    }
                    if sim.board.is_on_board(cell.x - 1, cell.y) && sim.board.get_entity_on_cell(cell.x - 1, cell.y).is_none() && v.can_be_moved(sim) {
                        // unit in the path is moved to the left
                        v.move_to(sim, cell.x - 1, cell.y, true);
                        sim[v].cooldown = 500.0;
                    } else if sim.board.is_on_board(cell.x + 1, cell.y) && sim.board.get_entity_on_cell(cell.x + 1, cell.y).is_none() && v.can_be_moved(sim) {
                        // unit in the path is moved to the right
                        v.move_to(sim, cell.x + 1, cell.y, true);
                        sim[v].cooldown = 500.0;
                    } else {
                        // the path is blocked, stop the effect
                        is_blocked = true;
                    }
                }
            }
            if !is_blocked {
                farthest_reached = (cell.x, cell.y);
            }
        });

        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        if farthest_reached.0 != tx || farthest_reached.1 != ty {
            board::swap_cells(sim, tx, ty, farthest_reached.0, farthest_reached.1);
        }

        for enemy in enemies_hit {
            // upstream: enemy.status.triggerFlinch(4000, pokemon)
            crate::models::status::trigger_flinch_on(sim, enemy, pokemon, 4000.0, None);
            enemy.add_defense(sim, -defense_debuff, pokemon, 1.0, crit, false);
            enemy.handle_special_damage(sim, damage, AttackType::PHYSICAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::THUNDEROUS_KICK, ThunderousKickStrategy);
}
