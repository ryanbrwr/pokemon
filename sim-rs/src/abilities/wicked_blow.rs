//! port of core/abilities/wicked-blow.ts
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

pub struct WickedBlowStrategy;

impl AbilityStrategy for WickedBlowStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of wicked-blow.ts:WickedBlowStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let _ = crit;
        default_process(sim, pokemon, target, true, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 45.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), true, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WICKED_BLOW, WickedBlowStrategy);
}
