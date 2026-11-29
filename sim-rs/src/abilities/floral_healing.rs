//! port of core/abilities/floral-healing.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, Item};

pub struct FloralHealingStrategy;

impl AbilityStrategy for FloralHealingStrategy {
    // port of floral-healing.ts:FloralHealingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        if !sim[pokemon].items.has(Item::COMFEY) {
            // if comfey is hold item, super.process() is explicitly not called (avoids an infinite oncast loop)
            default_process(sim, pokemon, target, crit, prevent);
        }
        let max_pp = sim[pokemon].max_pp;
        pokemon.handle_heal(sim, max_pp, pokemon, 0.0, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FLORAL_HEALING, FloralHealingStrategy);
}
