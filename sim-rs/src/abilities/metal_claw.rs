//! port of core/abilities/metal-claw.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct MetalClawStrategy;

impl AbilityStrategy for MetalClawStrategy {
    // port of metal-claw.ts:MetalClawStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let atk_buff = by_stars(&[2.0, 4.0, 6.0, 12.0], sim[pokemon].stars, 12.0);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
        pokemon.add_attack(sim, atk_buff, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::METAL_CLAW, MetalClawStrategy);
}
