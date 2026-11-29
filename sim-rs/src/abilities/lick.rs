//! port of core/abilities/lick.ts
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

pub struct LickStrategy;

impl AbilityStrategy for LickStrategy {

    // port of lick.ts:LickStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        status::trigger_confusion(sim, target, 3000.0, Some(pokemon), false);
        status::trigger_paralysis(sim, target, 3000.0, Some(pokemon), false);
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LICK, LickStrategy);
}
