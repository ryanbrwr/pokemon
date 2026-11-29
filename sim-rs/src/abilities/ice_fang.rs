//! port of core/abilities/ice-fang.ts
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

pub struct IceFangStrategy;

impl AbilityStrategy for IceFangStrategy {

    // port of ice-fang.ts:IceFangStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let freeze_duration = by_stars(&[1000.0, 1500.0, 2000.0, 2500.0], sim[pokemon].stars, 2500.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_freeze(sim, target, freeze_duration, Some(pokemon));
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ICE_FANG, IceFangStrategy);
}
