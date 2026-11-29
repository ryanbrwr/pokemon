//! port of core/abilities/rock-smash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct RockSmashStrategy;

impl AbilityStrategy for RockSmashStrategy {
    // port of rock-smash.ts:RockSmashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let armor_break_duration = by_stars(&[3000.0, 6000.0, 9000.0, 18000.0], sim[pokemon].stars, 18000.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_armor_reduction(sim, target, armor_break_duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROCK_SMASH, RockSmashStrategy);
}
