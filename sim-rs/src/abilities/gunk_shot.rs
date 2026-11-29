//! port of core/abilities/gunk-shot.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct GunkShotStrategy;

impl AbilityStrategy for GunkShotStrategy {
    // port of gunk-shot.ts:GunkShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[50.0, 100.0, 200.0, 400.0], sim[pokemon].stars, 400.0);
        let base_duration = by_stars(&[2000.0, 4000.0, 8000.0, 16000.0], sim[pokemon].stars, 16000.0);
        let duration = js::round(base_duration * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_poison(sim, target, duration, Some(pokemon));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GUNK_SHOT, GunkShotStrategy);
}
