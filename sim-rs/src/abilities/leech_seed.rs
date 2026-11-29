//! port of core/abilities/leech-seed.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct LeechSeedStrategy;

impl AbilityStrategy for LeechSeedStrategy {
    // port of leech-seed.ts:LeechSeedStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let duration = by_stars(&[3000.0, 6000.0, 12000.0, 24000.0], sim[pokemon].stars, 24000.0);
        let heal = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        pokemon.handle_heal(sim, heal, pokemon, 1.0, crit);
        status::trigger_poison(sim, target, duration, Some(pokemon));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LEECH_SEED, LeechSeedStrategy);
}
