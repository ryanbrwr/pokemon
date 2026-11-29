//! port of core/abilities/dizzy-punch.ts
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

pub struct DizzyPunchStrategy;

impl AbilityStrategy for DizzyPunchStrategy {

    // port of dizzy-punch.ts:DizzyPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let mut damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        if sim[target].shield > 0.0 {
            damage *= 2.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_confusion(sim, target, 3000.0, Some(pokemon), false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DIZZY_PUNCH, DizzyPunchStrategy);
}
