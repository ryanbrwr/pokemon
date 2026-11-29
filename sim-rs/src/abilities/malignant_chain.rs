//! port of core/abilities/malignant-chain.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct MalignantChainStrategy;

impl AbilityStrategy for MalignantChainStrategy {
    // port of malignant-chain.ts:MalignantChainStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let duration = js::round(
            by_stars(&[3000.0, 3000.0, 3000.0, 6000.0], sim[pokemon].stars, 6000.0) * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 },
        );
        status::trigger_possessed(sim, target, duration, pokemon);
        let nb_stacks = by_stars(&[3.0, 3.0, 3.0, 6.0], sim[pokemon].stars, 6.0);
        let mut i = 0.0;
        while i < nb_stacks {
            status::trigger_poison(sim, target, duration, Some(pokemon));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MALIGNANT_CHAIN, MalignantChainStrategy);
}
