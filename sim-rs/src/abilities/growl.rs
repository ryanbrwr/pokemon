//! port of core/abilities/growl.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct GrowlStrategy;

impl AbilityStrategy for GrowlStrategy {
    // port of growl.ts:GrowlStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let atk_debuff = by_stars(&[3.0, 5.0, 7.0, 14.0], sim[pokemon].stars, 14.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_flinch(sim, v, 3000.0, Some(pokemon));
                    v.add_attack(sim, -atk_debuff, pokemon, 1.0, crit, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GROWL, GrowlStrategy);
}
