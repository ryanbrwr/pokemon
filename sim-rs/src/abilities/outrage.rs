//! port of core/abilities/outrage.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct OutrageStrategy;

impl AbilityStrategy for OutrageStrategy {
    // port of outrage.ts:OutrageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        status::trigger_confusion(sim, pokemon, 2000.0, Some(pokemon), false);
        let damage = js::round(sim[pokemon].atk * by_stars(&[3.0, 3.0, 3.0, 6.0], sim[pokemon].stars, 6.0));
        let tteam = sim[target].team;
        let mut list: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == tteam && *v != target)
            .collect();
        list.push(target);
        for v in list {
            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OUTRAGE, OutrageStrategy);
}
