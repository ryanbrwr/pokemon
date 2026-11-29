//! port of core/abilities/octolock.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct OctolockStrategy;

impl AbilityStrategy for OctolockStrategy {
    // port of octolock.ts:OctolockStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 90.0, 180.0], sim[pokemon].stars, 180.0);
        let duration = by_stars(&[3000.0, 3000.0, 6000.0, 10000.0], sim[pokemon].stars, 10000.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_locked(sim, target, duration);
        status::trigger_armor_reduction(sim, target, duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OCTOLOCK, OctolockStrategy);
}
