//! port of core/abilities/surging-strikes.ts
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

pub struct SurgingStrikesStrategy;

impl AbilityStrategy for SurgingStrikesStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of surging-strikes.ts:SurgingStrikesStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, _crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, true, prevent);
        let Some(target) = target else { return };
        let damage = sim[pokemon].atk * by_stars(&[1.0, 1.0, 1.0, 2.0], sim[pokemon].stars, 2.0);
        let nb_hits = 3;
        for i in 0..nb_hits {
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), true, true);
                },
                i as f64 * 200.0,
            );
            sim[pokemon].commands.push(cmd);
        }
        sim[pokemon].cooldown += 200.0 * nb_hits as f64;
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SURGING_STRIKES, SurgingStrikesStrategy);
}
