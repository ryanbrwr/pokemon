//! port of core/abilities/double-edge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Item};
use crate::js::by_stars;

pub struct DoubleEdgeStrategy;

impl AbilityStrategy for DoubleEdgeStrategy {
    // port of double-edge.ts:DoubleEdgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[55.0, 110.0, 220.0, 440.0], sim[pokemon].stars, 440.0);
        let recoil = by_stars(&[20.0, 40.0, 60.0, 80.0], sim[pokemon].stars, 80.0);
        target.handle_special_damage(sim, damage, AttackType::PHYSICAL, Some(pokemon), crit, true);
        if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
            pokemon.handle_special_damage(sim, recoil, AttackType::PHYSICAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DOUBLE_EDGE, DoubleEdgeStrategy);
}
