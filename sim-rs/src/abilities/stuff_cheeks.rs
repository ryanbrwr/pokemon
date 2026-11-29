//! port of core/abilities/stuff-cheeks.ts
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

pub struct StuffCheeksStrategy;

impl AbilityStrategy for StuffCheeksStrategy {

    // port of stuff-cheeks.ts:StuffCheeksStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let berries: Vec<Item> = sim[pokemon].items.values().into_iter().filter(|i| BERRIES.contains(i)).collect();
        let held_berry = sim.pick_random_in(&berries);
        if let Some(held_berry) = held_berry {
            pokemon.eat_berry(sim, held_berry, None, true, 1.0, crit);
        } else {
            let berry = sim.pick_random_in(&NON_SPECIAL_BERRIES).expect("non-empty");
            pokemon.add_item(sim, berry, true);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STUFF_CHEEKS, StuffCheeksStrategy);
}
