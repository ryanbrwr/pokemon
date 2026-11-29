//! port of core/abilities/gigaton-hammer.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct GigatonHammerStrategy;

impl AbilityStrategy for GigatonHammerStrategy {
    // port of gigaton-hammer.ts:GigatonHammerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[100.0, 200.0, 400.0, 800.0], sim[pokemon].stars, 800.0);
        status::trigger_fatigue(sim, pokemon, 6000.0, Some(pokemon), false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GIGATON_HAMMER, GigatonHammerStrategy);
}
