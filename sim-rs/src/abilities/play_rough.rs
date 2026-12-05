//! port of core/abilities/play-rough.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct PlayRoughStrategy;

impl AbilityStrategy for PlayRoughStrategy {
    // port of play-rough.ts:PlayRoughStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        status::trigger_charm(sim, target, 2500.0, Some(pokemon), false);
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0, 480.0], sim[pokemon].stars, 480.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PLAY_ROUGH, PlayRoughStrategy);
}
