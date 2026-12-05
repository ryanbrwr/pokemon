//! port of core/abilities/roar.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board::{self, Cell};
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct RoarStrategy;

impl AbilityStrategy for RoarStrategy {
    // port of roar.ts:RoarStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0, 320.0], sim[pokemon].stars, 320.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let mut farthest_empty_cell: Option<Cell> = None;
        board::effect_in_orientation(sim, pokemon, Ok(target), None, |sim, cell| {
            if let Some(v) = cell.value {
                if target != v {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                    let (tx, ty, vx, vy) = (sim[target].position_x, sim[target].position_y, sim[v].position_x, sim[v].position_y);
                    board::swap_cells(sim, tx, ty, vx, vy);
                }
            }
            if cell.value.is_none() {
                farthest_empty_cell = Some(cell);
            }
        });
        if let Some(c) = farthest_empty_cell {
            let (tx, ty) = (sim[target].position_x, sim[target].position_y);
            board::swap_cells(sim, tx, ty, c.x, c.y);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROAR, RoarStrategy);
}
