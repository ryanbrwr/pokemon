//! port of core/abilities/shields-up.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{pkm_index, Ability, Pkm};

pub struct ShieldsUpStrategy;

impl AbilityStrategy for ShieldsUpStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shields-up.ts:ShieldsUpStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        sim[pokemon].index = pkm_index(Pkm::MINIOR).unwrap_or("");
        sim[pokemon].name = Pkm::MINIOR;
        sim[pokemon].skill = Ability::SHIELDS_DOWN;
        sim[pokemon].cooldown = 0.0;
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHIELDS_UP, ShieldsUpStrategy);
}
