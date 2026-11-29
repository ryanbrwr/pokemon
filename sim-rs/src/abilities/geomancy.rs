//! port of core/abilities/geomancy.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct GeomancyStrategy;

impl AbilityStrategy for GeomancyStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of geomancy.ts:GeomancyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let atk = by_stars(&[15.0, 15.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        pokemon.add_attack(sim, atk, pokemon, 1.0, crit, false);
        let spe_def = by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        pokemon.add_special_defense(sim, spe_def, pokemon, 1.0, crit, false);
        pokemon.add_speed(sim, 15.0, pokemon, 0.0, false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GEOMANCY, GeomancyStrategy);
}
