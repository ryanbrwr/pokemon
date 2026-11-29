//! port of core/abilities/bug-buzz.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct BugBuzzStrategy;

impl AbilityStrategy for BugBuzzStrategy {
    // port of bug-buzz.ts:BugBuzzStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        if sim[target].status.paralysis {
            damage *= 2.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BUG_BUZZ, BugBuzzStrategy);
}
