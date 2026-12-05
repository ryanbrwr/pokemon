//! port of core/abilities/hyper-beam.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct HyperBeamStrategy;

impl AbilityStrategy for HyperBeamStrategy {
    // port of hyper-beam.ts:HyperBeamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        sim[pokemon].cooldown = 1000.0;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let damage = by_stars(&[65.0, 130.0, 250.0, 500.0, 1000.0], sim[pokemon].stars, 1000.0);
                board::effect_in_line(sim, pokemon, target, |sim, cell| {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                });
                status::trigger_fatigue(sim, pokemon, 5000.0, Some(pokemon), false);
            },
            1000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYPER_BEAM, HyperBeamStrategy);
}
