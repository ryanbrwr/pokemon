//! port of core/abilities/raging-bull.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct RagingBullStrategy;



impl AbilityStrategy for RagingBullStrategy {
    // port of raging-bull.ts:RagingBullStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        crate::models::status::trigger_armor_reduction_on(sim, target, pokemon, 3000.0);
        let s = &mut sim[target].status;
        s.reflect_cooldown = 0.0;
        s.reflect = false;
        s.protect_cooldown = 0.0;
        s.protect = false;
        s.magic_bounce = false;
        s.magic_bounce_cooldown = 0.0;
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RAGING_BULL, RagingBullStrategy);
}
