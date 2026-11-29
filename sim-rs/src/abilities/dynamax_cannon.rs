//! port of core/abilities/dynamax-cannon.ts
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

pub struct DynamaxCannonStrategy;

impl AbilityStrategy for DynamaxCannonStrategy {

    // port of dynamax-cannon.ts:DynamaxCannonStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage_ratio = by_stars(&[0.3, 0.4, 0.5, 0.7], sim[pokemon].stars, 0.7);
        crate::core::board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let d = js::ceil(sim[v].max_hp * damage_ratio);
                    v.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        });
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DYNAMAX_CANNON, DynamaxCannonStrategy);
}
