//! port of core/abilities/no-retreat.ts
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

pub struct NoRetreatStrategy;

impl AbilityStrategy for NoRetreatStrategy {
    // port of no-retreat.ts:NoRetreatStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        // `[...effectsSet].find(e => e instanceof FalinksFormationEffect)?.stacks ?? 0`
        let nb_falinks = sim[pokemon]
            .effects_set
            .values()
            .into_iter()
            .find_map(|e| crate::effects::downcast::<crate::effects::passives::FalinksFormationEffect>(&e).map(|f| f.stacks.get()))
            .unwrap_or(0.0);
        if nb_falinks > 0.0 {
            let Some(target) = target else { return };
            pokemon.add_attack(sim, nb_falinks, pokemon, 0.0, false, false);
            pokemon.add_defense(sim, nb_falinks, pokemon, 0.0, false, false);
            pokemon.add_special_defense(sim, nb_falinks, pokemon, 0.0, false, false);
            pokemon.add_speed(sim, nb_falinks * 5.0, pokemon, 0.0, false, false);
            let damage = by_stars(&[20.0, 20.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
            let mut i = 0.0;
            while i < nb_falinks {
                let cmd = SimulationCommand::delayed(
                    move |sim: &mut Simulation| {
                        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    },
                    i * 100.0,
                );
                sim[pokemon].commands.push(cmd);
                i += 1.0;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NO_RETREAT, NoRetreatStrategy);
}
