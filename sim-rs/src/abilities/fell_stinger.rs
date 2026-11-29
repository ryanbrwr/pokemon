//! port of core/abilities/fell-stinger.ts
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

pub struct FellStingerStrategy;

impl AbilityStrategy for FellStingerStrategy {

    // port of fell-stinger.ts:FellStingerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage_multiplier = by_stars(&[4.0, 4.0, 4.0, 8.0], sim[pokemon].stars, 9.0);
        let damage = damage_multiplier * sim[pokemon].base_atk;
        let res = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if res.death && !sim[pokemon].is_spawn {
            let v = 0.3 * sim[pokemon].base_atk;
            pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FELL_STINGER, FellStingerStrategy);
}
