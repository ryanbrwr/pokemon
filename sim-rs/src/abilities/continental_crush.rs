//! port of core/abilities/continental-crush.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use std::rc::Rc;
use crate::core::board::Cell;

pub struct ContinentalCrushStrategy;

impl AbilityStrategy for ContinentalCrushStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of continental-crush.ts:ContinentalCrushStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[100.0, 200.0, 300.0, 400.0, 800.0], sim[pokemon].stars, 800.0);
        let radius_damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let base_delay = 5000.0;
        let delay_reduction_per_rock_ally = 0.1;
        let team = sim[pokemon].team;
        let rock_allies_count = sim.board.cells.iter().flatten().filter(|e| sim[**e].team == team && e.has_synergy(sim, Synergy::ROCK)).count() as f64;
        let delay = at_least(500.0, base_delay * (1.0 - delay_reduction_per_rock_ally * rock_allies_count));

        let mut max_enemy_count = 0;
        let mut best_cell = (BOARD_WIDTH / 2, BOARD_HEIGHT / 2);
        for c in sim.board.for_each_cell() {
            let n = sim.board.get_adjacent_cells(c.x, c.y, true).iter().filter(|cell| cell.value.map(|v| sim[v].team != team).unwrap_or(false)).count();
            if n > max_enemy_count {
                max_enemy_count = n;
                best_cell = (c.x, c.y);
            }
        }
        let (bx, by) = best_cell;
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let team = sim[pokemon].team;
                let enemies_hit_directly: Vec<Eid> = sim.board.get_adjacent_cells(bx, by, true).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
                for &enemy in &enemies_hit_directly {
                    enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
                let enemies_knockback: Vec<Eid> = sim
                    .board
                    .get_cells_in_radius(bx, by, 3.0, false)
                    .into_iter()
                    .filter_map(|c| c.value)
                    .filter(|v| sim[*v].team != team && !enemies_hit_directly.contains(v))
                    .collect();
                for enemy in enemies_knockback {
                    let mut farthest_empty_cell: Option<(i32, i32)> = None;
                    let mut blocked = false;
                    effect_in_orientation_from(sim, bx, by, team, pokemon, enemy, |_sim, cell| {
                        if cell.value.map(|v| v != enemy).unwrap_or(false) {
                            blocked = true;
                        } else {
                            farthest_empty_cell = Some((cell.x, cell.y));
                        }
                    });
                    let can_be_moved = farthest_empty_cell.is_some() && enemy.can_be_moved(sim);
                    // push as far as possible
                    enemy.handle_special_damage(sim, radius_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if can_be_moved {
                        if let Some((x, y)) = farthest_empty_cell {
                            enemy.move_to(sim, x, y, true);
                        }
                    }
                }
            },
            delay,
        ));
    }
}

// port of board.ts:effectInOrientation for a plain `{ positionX, positionY, team }` origin and an
// entity target (no maxRange). `caster` only feeds board.orientation, whose confusion branch a
// plain object never takes (and dx = dy = 0 cannot happen here).
fn effect_in_orientation_from(sim: &mut Simulation, ox: i32, oy: i32, team: Team, caster: Eid, target: Eid, mut effect: impl FnMut(&mut Simulation, Cell)) {
    let (tx, ty) = (sim[target].position_x, sim[target].position_y);
    let o = board::orientation(sim, ox, oy, tx, ty, caster, None);
    let mut targets_hit = 0;
    let mut apply = |sim: &mut Simulation, x: i32, y: i32| {
        let value = sim.board.get_entity_on_cell(x, y);
        if let Some(v) = value {
            if sim[v].team != team {
                targets_hit += 1;
            }
        }
        effect(sim, Cell { x, y, value });
    };
    let (rows, cols) = (sim.board.rows, sim.board.columns);
    let (dx, dy) = match o {
        Orientation::UP => (0, 1),
        Orientation::UPRIGHT => (1, 1),
        Orientation::RIGHT => (1, 0),
        Orientation::DOWNRIGHT => (1, -1),
        Orientation::DOWN => (0, -1),
        Orientation::DOWNLEFT => (-1, -1),
        Orientation::LEFT => (-1, 0),
        Orientation::UPLEFT => (-1, 1),
    };
    let (mut x, mut y) = (ox + dx, oy + dy);
    while x >= 0 && x < cols && y >= 0 && y < rows {
        apply(sim, x, y);
        x += dx;
        y += dy;
    }
    if targets_hit == 0 {
        // should at least touch the original target
        effect(sim, Cell { x: tx, y: ty, value: Some(target) });
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CONTINENTAL_CRUSH, ContinentalCrushStrategy);
}
