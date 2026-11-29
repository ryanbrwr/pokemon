//! port of core/abilities/stomp.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct StompStrategy;

impl AbilityStrategy for StompStrategy {
    // port of stomp.ts:StompStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage_factor = by_stars(&[3.0, 4.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
        let damage = sim[pokemon].atk * damage_factor;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STOMP, StompStrategy);
}
