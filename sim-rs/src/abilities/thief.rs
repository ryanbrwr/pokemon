//! port of core/abilities/thief.ts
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

pub struct ThiefStrategy;

impl AbilityStrategy for ThiefStrategy {
    // port of thief.ts:ThiefStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        if target != pokemon {
            let mut i = 0;
            while i < sim[target].items.slot_count() {
                if let Some(item) = sim[target].items.slot(i) {
                    let removed = target.remove_item(sim, item, false);
                    if removed {
                        pokemon.add_item(sim, item, false);
                    }
                }
                i += 1;
            }
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::THIEF, ThiefStrategy);
}
