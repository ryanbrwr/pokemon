//! port of core/abilities/abilities.ts:EncoreStrategy
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::enums::Ability;

pub struct EncoreStrategy;

impl AbilityStrategy for EncoreStrategy {
    // port of abilities.ts:EncoreStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let inimitable = &crate::data::data().inimitable_abilities;
        let abilities_cast = if sim[pokemon].team == Team::BLUE_TEAM { &sim.blue_abilities_cast } else { &sim.red_abilities_cast };
        let last_ability_used = abilities_cast.iter().rev().find(|a| !inimitable.contains(a)).copied();
        if let Some(a) = last_ability_used {
            crate::abilities::process(sim, a, pokemon, target, crit, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ENCORE, EncoreStrategy);
}
