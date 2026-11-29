//! port of core/abilities/torment.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct TormentStrategy;

impl AbilityStrategy for TormentStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of torment.ts:TormentStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let boost = by_stars(&[20.0, 35.0, 50.0, 65.0], sim[pokemon].stars, 65.0);
        pokemon.add_speed(sim, boost, pokemon, 1.0, crit, false);
        pokemon.reset_cooldown(sim, 500.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TORMENT, TormentStrategy);
}
