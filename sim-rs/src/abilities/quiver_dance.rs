//! port of core/abilities/quiver-dance.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct QuiverDanceStrategy;

impl AbilityStrategy for QuiverDanceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of quiver-dance.ts:QuiverDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let v = by_stars(&[3.0, 4.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
        pokemon.add_attack(sim, v, pokemon, 1.0, crit, false);
        let v = by_stars(&[3.0, 4.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
        pokemon.add_special_defense(sim, v, pokemon, 1.0, crit, false);
        let v = by_stars(&[10.0, 10.0, 10.0, 15.0], sim[pokemon].stars, 15.0);
        pokemon.add_speed(sim, v, pokemon, 1.0, crit, false);
        pokemon.add_ability_power(sim, 20.0, pokemon, 0.0, false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::QUIVER_DANCE, QuiverDanceStrategy);
}
