//! port of core/abilities/secret-sword.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SecretSwordStrategy;

impl AbilityStrategy for SecretSwordStrategy {
    // port of secret-sword.ts:SecretSwordStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[50.0, 100.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        let damage_type = if sim[pokemon].count.fighting_block_count >= 20.0 { AttackType::TRUE } else { AttackType::SPECIAL };
        target.handle_special_damage(sim, damage, damage_type, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SECRET_SWORD, SecretSwordStrategy);
}
