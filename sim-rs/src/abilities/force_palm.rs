//! port of core/abilities/force-palm.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board::{self, Cell};
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct ForcePalmStrategy;

impl AbilityStrategy for ForcePalmStrategy {
    // port of force-palm.ts:ForcePalmStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let additional_damage = if sim[target].status.paralysis { by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0) } else { 0.0 };
        let damage = js::round(by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0) + sim[target].max_hp * 0.1 + additional_damage);
        if sim[target].status.paralysis {
            let mut farthest_empty_cell: Option<Cell> = None;
            board::effect_in_orientation(sim, pokemon, Ok(target), None, |_sim, cell| {
                if cell.value.is_none() {
                    farthest_empty_cell = Some(cell);
                }
            });
            if let Some(c) = farthest_empty_cell {
                target.move_to(sim, c.x, c.y, true);
            }
        } else {
            status::trigger_paralysis(sim, target, 6000.0, Some(pokemon), false);
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FORCE_PALM, ForcePalmStrategy);
}
