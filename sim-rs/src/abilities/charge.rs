//! port of core/abilities/charge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, EffectEnum};

pub struct ChargeStrategy;

impl AbilityStrategy for ChargeStrategy {
    // port of charge.ts:ChargeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        sim[pokemon].effects.add(EffectEnum::CHARGE);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CHARGE, ChargeStrategy);
}
