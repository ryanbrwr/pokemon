//! port of core/abilities/chain-crazed.ts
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

pub struct ChainCrazedStrategy;

impl AbilityStrategy for ChainCrazedStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of chain-crazed.ts:ChainCrazedStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        status::trigger_poison(sim, pokemon, 3000.0, Some(pokemon));
        let stars = sim[pokemon].stars;
        let speed_buff = by_stars(&[10.0, 15.0, 20.0, 25.0], stars, 25.0);
        let attack_buff = by_stars(&[5.0, 10.0, 15.0, 20.0], stars, 20.0);
        let defense_buff = by_stars(&[3.0, 6.0, 10.0, 15.0], stars, 15.0);
        pokemon.add_speed(sim, speed_buff, pokemon, 0.0, false, false);
        pokemon.add_attack(sim, attack_buff, pokemon, 1.0, crit, false);
        pokemon.add_defense(sim, defense_buff, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CHAIN_CRAZED, ChainCrazedStrategy);
}
