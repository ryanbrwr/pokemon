//! port of core/abilities/metal-burst.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct MetalBurstStrategy;

impl AbilityStrategy for MetalBurstStrategy {
    // port of metal-burst.ts:MetalBurstStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let base = by_stars(&[10.0, 20.0, 30.0, 50.0], sim[pokemon].stars, 50.0);
        let damage = js::floor(base + (base / 10.0) * sim[pokemon].count.fighting_block_count);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::METAL_BURST, MetalBurstStrategy);
}
