//! port of core/abilities/overheat.ts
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

pub struct OverheatStrategy;

impl AbilityStrategy for OverheatStrategy {

    // port of overheat.ts:OverheatStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let cells = sim.board.get_cells_in_radius(sim[target].position_x, sim[target].position_y, 4.0, true);
        for cell in cells {
            let unit = cell.value;
            if let Some(unit) = unit {
                if sim[pokemon].team != sim[unit].team {
                    let mut damage = by_stars(&[12.0, 25.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
                    if sim[unit].status.burn {
                        damage = js::round(damage * 1.3);
                    }
                    unit.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
                if sim[unit].status.freeze {
                    sim[unit].status.freeze_cooldown = 0.0;
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OVERHEAT, OverheatStrategy);
}
