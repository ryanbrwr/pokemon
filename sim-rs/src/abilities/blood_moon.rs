//! port of core/abilities/blood-moon.ts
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

pub struct BloodMoonStrategy;

impl AbilityStrategy for BloodMoonStrategy {

    // port of blood-moon.ts:BloodMoonStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage_mutiplier = by_stars(&[2.0, 2.0, 2.0, 4.0], sim[pokemon].stars, 4.0);
        let damage = js::round(damage_mutiplier * sim[pokemon].atk);
        crate::core::board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_wound(sim, v, 3000.0, Some(pokemon));
                }
            }
        });
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BLOOD_MOON, BloodMoonStrategy);
}
