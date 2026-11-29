//! port of core/abilities/defense-curl.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct DefenseCurlStrategy;

impl AbilityStrategy for DefenseCurlStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of defense-curl.ts:DefenseCurlStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let buff = by_stars(&[5.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        pokemon.add_defense(sim, buff, pokemon, 1.0, crit, false);
        pokemon.add_special_defense(sim, buff, pokemon, 1.0, crit, false);
        pokemon.reset_cooldown(sim, 250.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DEFENSE_CURL, DefenseCurlStrategy);
}
