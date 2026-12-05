//! port of core/abilities/reflect.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct ReflectStrategy;

impl AbilityStrategy for ReflectStrategy {
    // port of reflect.ts:ReflectStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let duration = by_stars(&[3000.0, 3000.0, 3000.0, 5000.0, 6000.0], sim[pokemon].stars, 6000.0);
        status::trigger_reflect(sim, pokemon, duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::REFLECT, ReflectStrategy);
}
