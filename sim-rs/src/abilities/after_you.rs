//! port of core/abilities/after-you.ts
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

pub struct AfterYouStrategy;

impl AbilityStrategy for AfterYouStrategy {

    // port of after-you.ts:AfterYouStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let pp_gain = by_stars(&[5.0, 10.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        let speed_gain = by_stars(&[5.0, 10.0, 15.0, 20.0], sim[pokemon].stars, 20.0);
        let nearest_allies = crate::core::pokemon_state::get_nearest_allies(sim, pokemon);
        let strongest = crate::core::unit_score::get_strongest_unit(sim, &nearest_allies);
        if let Some(ally) = strongest {
            ally.add_pp(sim, pp_gain, pokemon, 1.0, crit);
            ally.add_speed(sim, speed_gain, pokemon, 1.0, crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AFTER_YOU, AfterYouStrategy);
}
