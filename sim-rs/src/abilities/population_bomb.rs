//! port of core/abilities/population-bomb.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct PopulationBombStrategy;

impl AbilityStrategy for PopulationBombStrategy {
    // port of population-bomb.ts:PopulationBombStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = 10.0;
        let number_of_attacks = js::round(by_stars(&[4.0, 8.0, 12.0, 16.0, 32.0], sim[pokemon].stars, 32.0) * (1.0 + sim[pokemon].ap / 100.0));
        let mut i = 0.0;
        while i < number_of_attacks {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, false);
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::POPULATION_BOMB, PopulationBombStrategy);
}
