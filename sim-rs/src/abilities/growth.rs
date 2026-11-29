//! port of core/abilities/growth.ts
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

pub struct GrowthStrategy;

impl AbilityStrategy for GrowthStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of growth.ts:GrowthStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let mut attack_buff = by_stars(&[3.0, 5.0, 7.0, 14.0], sim[pokemon].stars, 14.0);
        let mut hp_buff = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        if sim.weather == Weather::ZENITH {
            attack_buff *= 2.0; // grows twice as fast if zenith weather
            hp_buff *= 2.0;
        }
        pokemon.add_attack(sim, attack_buff, pokemon, 1.0, crit, false);
        pokemon.add_max_hp(sim, hp_buff, pokemon, 1.0, crit, false);
        pokemon.reset_cooldown(sim, 250.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GROWTH, GrowthStrategy);
}
