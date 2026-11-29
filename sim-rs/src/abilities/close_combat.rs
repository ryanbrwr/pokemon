//! port of core/abilities/close-combat.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct CloseCombatStrategy;

impl AbilityStrategy for CloseCombatStrategy {
    // port of close-combat.ts:CloseCombatStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 65.0, 130.0, 260.0], sim[pokemon].stars, 260.0);
        pokemon.add_defense(sim, -2.0, pokemon, 0.0, false, false);
        pokemon.add_special_defense(sim, -2.0, pokemon, 0.0, false, false);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CLOSE_COMBAT, CloseCombatStrategy);
}
