//! port of core/abilities/fairy-lock.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct FairyLockStrategy;

impl AbilityStrategy for FairyLockStrategy {

    // port of fairy-lock.ts:FairyLockStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        status::trigger_locked(sim, target, 5000.0);
        let team = sim[pokemon].team;
        let cells: Vec<crate::core::board::Cell> = sim
            .board
            .get_adjacent_cells(sim[target].position_x, sim[target].position_y, true)
            .into_iter()
            .filter(|c| c.value.map(|v| sim[v].team != team).unwrap_or(false))
            .collect();
        let damage = by_stars(&[50.0, 70.0, 90.0, 180.0], sim[pokemon].stars, 180.0);
        let n = cells.len() as f64;
        for cell in cells {
            if let Some(v) = cell.value {
                v.handle_special_damage(sim, js::round(damage / n), AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FAIRY_LOCK, FairyLockStrategy);
}
