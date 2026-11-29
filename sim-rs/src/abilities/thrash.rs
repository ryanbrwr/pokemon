//! port of core/abilities/thrash.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct ThrashStrategy;

impl AbilityStrategy for ThrashStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of thrash.ts:ThrashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let atk_buff = by_stars(&[100.0, 100.0, 120.0, 150.0], sim[pokemon].stars, 150.0);
        let v = js::floor(atk_buff / 100.0 * sim[pokemon].base_atk);
        pokemon.add_attack(sim, v, pokemon, 1.0, crit, false);
        status::trigger_confusion(sim, pokemon, 3000.0, Some(pokemon), false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::THRASH, ThrashStrategy);
}
