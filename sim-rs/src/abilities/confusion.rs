//! port of core/abilities/confusion.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct ConfusionStrategy;

impl AbilityStrategy for ConfusionStrategy {
    // port of confusion.ts:ConfusionStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let confusion_duration = by_stars(&[3000.0, 5000.0, 7000.0, 10000.0], sim[pokemon].stars, 10000.0);
        let damage = by_stars(&[75.0, 150.0, 300.0, 500.0], sim[pokemon].stars, 500.0);
        if sim[target].status.confusion {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        } else {
            status::trigger_silence(sim, target, confusion_duration, Some(pokemon));
            status::trigger_confusion(sim, target, confusion_duration, Some(pokemon), false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CONFUSION, ConfusionStrategy);
}
