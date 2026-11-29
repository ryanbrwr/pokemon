//! port of core/abilities/cut.ts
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

pub struct CutStrategy;

impl AbilityStrategy for CutStrategy {

    // port of cut.ts:CutStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage_factor = by_stars(&[0.2, 0.3, 0.4, 0.8], sim[pokemon].stars, 0.8);
        let damage = damage_factor * sim[target].max_hp;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_wound(sim, target, 5000.0, Some(pokemon));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CUT, CutStrategy);
}
