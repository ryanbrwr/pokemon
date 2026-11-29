//! port of core/abilities/guillotine.ts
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

pub struct GuillotineStrategy;

impl AbilityStrategy for GuillotineStrategy {

    // port of guillotine.ts:GuillotineStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = sim[pokemon].atk * by_stars(&[3.0, 3.0, 3.0, 6.0], sim[pokemon].stars, 6.0);
        let res = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if res.death {
            let v = sim[pokemon].max_pp * 0.5;
            pokemon.add_pp(sim, v, pokemon, 0.0, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GUILLOTINE, GuillotineStrategy);
}
