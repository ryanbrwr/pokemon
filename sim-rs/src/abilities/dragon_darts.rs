//! port of core/abilities/dragon-darts.ts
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

pub struct DragonDartsStrategy;

impl AbilityStrategy for DragonDartsStrategy {

    // port of dragon-darts.ts:DragonDartsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        for _ in 0..3 {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
        if sim[target].hp <= 0.0 {
            let pp_regained = by_stars(&[40.0, 40.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
            pokemon.add_pp(sim, pp_regained, pokemon, 0.0, false);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAGON_DARTS, DragonDartsStrategy);
}
