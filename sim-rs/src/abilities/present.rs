//! port of core/abilities/present.ts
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

pub struct PresentStrategy;

impl AbilityStrategy for PresentStrategy {

    // port of present.ts:PresentStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let r = sim.rng.next();
        let chance = js::pow(r, 1.0 - sim[pokemon].luck / 100.0);
        let stars = sim[pokemon].stars;
        let dmg80 = by_stars(&[20.0, 40.0, 80.0, 160.0], stars, 160.0);
        let dmg150 = by_stars(&[50.0, 100.0, 150.0, 300.0], stars, 300.0);
        let dmg300 = by_stars(&[100.0, 200.0, 300.0, 600.0], stars, 600.0);
        if chance < 0.1 {
            target.handle_heal(sim, 50.0, pokemon, 0.0, false);
        } else if chance < 0.5 {
            target.handle_special_damage(sim, dmg80, AttackType::SPECIAL, Some(pokemon), crit, true);
        } else if chance < 0.8 {
            target.handle_special_damage(sim, dmg150, AttackType::SPECIAL, Some(pokemon), crit, true);
        } else {
            target.handle_special_damage(sim, dmg300, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PRESENT, PresentStrategy);
}
