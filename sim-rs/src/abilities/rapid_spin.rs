//! port of core/abilities/rapid-spin.ts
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

pub struct RapidSpinStrategy;

impl AbilityStrategy for RapidSpinStrategy {

    // port of rapid-spin.ts:RapidSpinStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let buff_amount = js::round(0.5 * sim[pokemon].atk);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.add_defense(sim, buff_amount, pokemon, 1.0, crit, false);
        pokemon.add_special_defense(sim, buff_amount, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RAPID_SPIN, RapidSpinStrategy);
}
