//! port of core/abilities/rollout.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct RolloutStrategy;

impl AbilityStrategy for RolloutStrategy {
    // port of rollout.ts:RolloutStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let multiplier = 2.0;
        let defense_boost = by_stars(&[2.0, 5.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        pokemon.add_defense(sim, defense_boost, pokemon, 1.0, crit, false);
        let damage = multiplier * sim[pokemon].def;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROLLOUT, RolloutStrategy);
}
