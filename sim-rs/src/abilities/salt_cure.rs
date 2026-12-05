//! port of core/abilities/salt-cure.ts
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

pub struct SaltCureStrategy;

impl AbilityStrategy for SaltCureStrategy {

    // port of salt-cure.ts:SaltCureStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let shield = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team == sim[pokemon].team {
                    v.add_shield(sim, shield, pokemon, 1.0, crit);
                    status::clear_negative_status(sim, v, Some(pokemon));
                } else if v.has_synergy(sim, Synergy::WATER) || v.has_synergy(sim, Synergy::STEEL) || v.has_synergy(sim, Synergy::GHOST) {
                    status::trigger_burn(sim, v, 5000.0, Some(pokemon));
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SALT_CURE, SaltCureStrategy);
}
