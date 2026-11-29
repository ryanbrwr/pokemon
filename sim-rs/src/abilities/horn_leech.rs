//! port of core/abilities/horn-leech.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;

pub struct HornLeechStrategy;

impl AbilityStrategy for HornLeechStrategy {
    // port of horn-leech.ts:HornLeechStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[2.0, 2.0, 3.0, 5.0], sim[pokemon].stars, 5.0) * sim[pokemon].atk;
        let r = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        // heal for 50% of the damage dealt
        let heal = js::round(r.taken_damage * 0.5);
        let overheal = at_least(0.0, heal - (sim[pokemon].max_hp - sim[pokemon].hp));
        pokemon.handle_heal(sim, heal, pokemon, 0.0, false);
        if overheal > 0.0 {
            pokemon.add_shield(sim, js::round(overheal * 0.5), pokemon, 0.0, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HORN_LEECH, HornLeechStrategy);
}
