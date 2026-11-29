//! port of core/abilities/seismic-toss.ts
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

pub struct SeismicTossStrategy;

impl AbilityStrategy for SeismicTossStrategy {

    // port of seismic-toss.ts:SeismicTossStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[5.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let level = match pokemon.player(sim) {
            Some(p) => sim.players[p].level,
            None => 5.0,
        };
        target.handle_special_damage(sim, damage * level, AttackType::TRUE, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SEISMIC_TOSS, SeismicTossStrategy);
}
