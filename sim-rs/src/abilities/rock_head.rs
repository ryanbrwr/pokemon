//! port of core/abilities/rock-head.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct RockHeadStrategy;

impl AbilityStrategy for RockHeadStrategy {
    // port of rock-head.ts:RockHeadStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = js::round(by_stars(&[1.2, 1.2, 1.5, 3.0], sim[pokemon].stars, 3.0) * (sim[pokemon].atk + sim[pokemon].def));
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROCK_HEAD, RockHeadStrategy);
}
