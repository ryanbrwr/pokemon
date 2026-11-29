//! port of core/abilities/shelter.ts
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

pub struct ShelterStrategy;

impl AbilityStrategy for ShelterStrategy {

    // port of shelter.ts:ShelterStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let def_gain = by_stars(&[3.0, 6.0, 12.0, 24.0], sim[pokemon].stars, 24.0);
        pokemon.add_defense(sim, def_gain, pokemon, 1.0, crit, false);
        let (tx, ty) = (sim[pokemon].target_x, sim[pokemon].target_y);
        crate::core::board::add_board_effect(sim, tx, ty, EffectEnum::SMOKE);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHELTER, ShelterStrategy);
}
