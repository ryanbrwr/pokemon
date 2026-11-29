//! port of core/abilities/moongeist-beam.ts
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

pub struct MoongeistBeamStrategy;

impl AbilityStrategy for MoongeistBeamStrategy {
    // port of moongeist-beam.ts:MoongeistBeamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                let amount = by_stars(&[60.0, 80.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
                if sim[v].team != sim[pokemon].team {
                    status::trigger_paralysis(sim, v, 3000.0, Some(pokemon), false);
                    v.handle_special_damage(sim, amount, AttackType::SPECIAL, Some(pokemon), crit, true);
                } else if v != pokemon {
                    v.add_shield(sim, amount, pokemon, 1.0, crit);
                }
            }
        });
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MOONGEIST_BEAM, MoongeistBeamStrategy);
}
