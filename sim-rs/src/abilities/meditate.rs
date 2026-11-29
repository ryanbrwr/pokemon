//! port of core/abilities/meditate.ts (`[Ability.MEDITATE]: meditateStrategy`)
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;

pub struct MeditateStrategy;

impl AbilityStrategy for MeditateStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of meditate.ts:MeditateStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = 1.0;
        let v = buff * sim[pokemon].base_atk;
        pokemon.add_attack(sim, v, pokemon, 1.0, crit, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MEDITATE, MeditateStrategy);
}
