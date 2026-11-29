//! port of core/abilities/water-pulse.ts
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

pub struct WaterPulseStrategy;

impl AbilityStrategy for WaterPulseStrategy {

    // port of water-pulse.ts:WaterPulseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[70.0, 140.0, 280.0, 500.0], sim[pokemon].stars, 500.0);
        let target_team = sim[target].team;
        let values: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[target].position_x, sim[target].position_y, true)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == target_team)
            .collect();
        for v in values {
            if sim.chance(0.3, Some(pokemon)) {
                status::trigger_confusion(sim, v, 2000.0, Some(pokemon), false);
            }
            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WATER_PULSE, WaterPulseStrategy);
}
