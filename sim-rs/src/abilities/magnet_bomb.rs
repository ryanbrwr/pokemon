//! port of core/abilities/magnet-bomb.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct MagnetBombStrategy;

impl AbilityStrategy for MagnetBombStrategy {
    // port of magnet-bomb.ts:MagnetBombStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let center_damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let lock_duration = 1500.0;
        target.handle_special_damage(sim, center_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_locked(sim, target, lock_duration);
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        for cell in sim.board.get_adjacent_cells(tx, ty, false) {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_locked(sim, v, lock_duration);
                }
            }
        }
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        let mapping: Vec<((i32, i32), Vec<(i32, i32)>)> = vec![
            ((tx - 1, ty), vec![(tx - 2, ty)]),
            ((tx + 1, ty), vec![(tx + 2, ty)]),
            ((tx, ty - 1), vec![(tx, ty - 2)]),
            ((tx, ty + 1), vec![(tx, ty + 2)]),
            ((tx - 1, ty - 1), vec![(tx - 2, ty - 1), (tx - 2, ty - 2), (tx - 1, ty - 2)]),
            ((tx + 1, ty - 1), vec![(tx + 2, ty - 1), (tx + 2, ty - 2), (tx + 1, ty - 2)]),
            ((tx - 1, ty + 1), vec![(tx - 2, ty + 1), (tx - 2, ty + 2), (tx - 1, ty + 2)]),
            ((tx + 1, ty + 1), vec![(tx + 2, ty + 1), (tx + 2, ty + 2), (tx + 1, ty + 2)]),
        ];
        for ((dest_x, dest_y), from) in mapping {
            let target_team = sim[target].team;
            let attracted: Vec<Eid> = from.iter().filter_map(|(x, y)| sim.board.get_entity_on_cell(*x, *y)).filter(|e| sim[*e].team == target_team && e.can_be_moved(sim)).collect();
            if !attracted.is_empty() && sim.board.get_entity_on_cell(dest_x, dest_y).is_none() {
                let attracted_enemy = sim.pick_random_in(&attracted).unwrap();
                attracted_enemy.move_to(sim, dest_x, dest_y, true);
                status::trigger_locked(sim, attracted_enemy, lock_duration);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGNET_BOMB, MagnetBombStrategy);
}
