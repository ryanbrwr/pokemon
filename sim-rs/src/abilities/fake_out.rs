//! port of core/abilities/fake-out.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct FakeOutStrategy;

impl AbilityStrategy for FakeOutStrategy {
    // port of fake-out.ts:FakeOutStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[40.0, 80.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        if sim[pokemon].ap >= 0.0 {
            status::trigger_flinch(sim, target, 3000.0, None);
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.add_ability_power(sim, -30.0, pokemon, 0.0, false, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FAKE_OUT, FakeOutStrategy);
}
