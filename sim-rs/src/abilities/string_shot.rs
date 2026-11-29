//! port of core/abilities/string-shot.ts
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

pub struct StringShotStrategy;

impl AbilityStrategy for StringShotStrategy {

    // port of string-shot.ts:StringShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        status::trigger_paralysis(sim, target, 5000.0, Some(pokemon), false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STRING_SHOT, StringShotStrategy);
}
