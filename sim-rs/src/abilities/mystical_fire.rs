//! port of core/abilities/mystical-fire.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct MysticalFireStrategy;

impl AbilityStrategy for MysticalFireStrategy {
    // port of mystical-fire.ts:MysticalFireStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let v = -by_stars(&[15.0, 20.0, 25.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        target.add_ability_power(sim, v, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MYSTICAL_FIRE, MysticalFireStrategy);
}
