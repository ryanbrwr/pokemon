//! port of core/abilities/magic-bounce.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::models::status;

pub struct MagicBounceStrategy;

impl AbilityStrategy for MagicBounceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of magic-bounce.ts:MagicBounceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        status::trigger_magic_bounce(sim, pokemon, 5000.0);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGIC_BOUNCE, MagicBounceStrategy);
}
