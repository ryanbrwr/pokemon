//! port of core/abilities/take-heart.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct TakeHeartStrategy;

impl AbilityStrategy for TakeHeartStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of take-heart.ts:TakeHeartStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let stat_buff = by_stars(&[4.0, 6.0, 8.0, 12.0], sim[pokemon].stars, 12.0);
        pokemon.add_attack(sim, stat_buff, pokemon, 1.0, crit, false);
        pokemon.add_special_defense(sim, stat_buff, pokemon, 1.0, crit, false);
        status::clear_negative_status(sim, pokemon, Some(pokemon));
        pokemon.reset_cooldown(sim, 100.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TAKE_HEART, TakeHeartStrategy);
}
