//! port of core/abilities/swagger.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct SwaggerStrategy;

impl AbilityStrategy for SwaggerStrategy {
    // port of swagger.ts:SwaggerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        // Confuses and enrage the target
        let base_duration = by_stars(&[1500.0, 2000.0, 3000.0, 5000.0], sim[pokemon].stars, 5000.0);
        let duration = js::round(base_duration * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 });
        status::trigger_confusion(sim, target, duration, Some(pokemon), false);
        status::trigger_rage(sim, target, duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SWAGGER, SwaggerStrategy);
}
