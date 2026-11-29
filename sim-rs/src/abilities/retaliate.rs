//! port of core/abilities/retaliate.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct RetaliateStrategy;

impl AbilityStrategy for RetaliateStrategy {
    // port of retaliate.ts:RetaliateStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let nb_fallen_allies = board::get_fallen_allies_count(sim, pokemon);
        let damage = sim[pokemon].atk * by_stars(&[1.5, 1.5, 1.5, 3.0], sim[pokemon].stars, 3.0);
        let mut i = 0.0;
        while i <= nb_fallen_allies {
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::RETALIATE, RetaliateStrategy);
}
