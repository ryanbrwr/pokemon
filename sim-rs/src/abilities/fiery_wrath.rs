//! port of core/abilities/fiery-wrath.ts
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

pub struct FieryWrathStrategy;

impl AbilityStrategy for FieryWrathStrategy {

    // port of fiery-wrath.ts:FieryWrathStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[30.0, 40.0, 50.0, 80.0], sim[pokemon].stars, f64::NAN);
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 4.0, false);
        for cell in cells {
            if let Some(unit) = cell.value {
                if sim[pokemon].team != sim[unit].team {
                    if sim.chance(0.5, Some(pokemon)) {
                        status::trigger_flinch(sim, unit, 4000.0, Some(pokemon));
                    }
                    unit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FIERY_WRATH, FieryWrathStrategy);
}
