//! port of core/abilities/parabolic-charge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct ParabolicChargeStrategy;

impl AbilityStrategy for ParabolicChargeStrategy {
    // port of parabolic-charge.ts:ParabolicChargeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let heal = by_stars(&[25.0, 50.0, 75.0, 100.0], sim[pokemon].stars, 100.0);
        let over_heal = js::max(0.0, heal + sim[pokemon].hp - sim[pokemon].max_hp);
        pokemon.handle_heal(sim, heal, pokemon, 0.0, false);
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0) + over_heal;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PARABOLIC_CHARGE, ParabolicChargeStrategy);
}
