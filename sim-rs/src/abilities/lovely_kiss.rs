//! port of core/abilities/lovely-kiss.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct LovelyKissStrategy;

impl AbilityStrategy for LovelyKissStrategy {
    // port of lovely-kiss.ts:LovelyKissStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        if sim[target].status.sleep {
            let damage = by_stars(&[50.0, 100.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        } else {
            let duration = js::round(
                by_stars(&[2000.0, 4000.0, 6000.0, 12000.0], sim[pokemon].stars, 12000.0) * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 },
            );
            status::trigger_sleep(sim, target, duration);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LOVELY_KISS, LovelyKissStrategy);
}
