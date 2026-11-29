//! port of core/abilities/nasty-plot.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct NastyPlotStrategy;

impl AbilityStrategy for NastyPlotStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of nasty-plot.ts:NastyPlotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = by_stars(&[4.0, 7.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        pokemon.add_attack(sim, buff, pokemon, 1.0, crit, false);
        pokemon.reset_cooldown(sim, 250.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NASTY_PLOT, NastyPlotStrategy);
}
