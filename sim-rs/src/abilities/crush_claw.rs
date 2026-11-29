//! port of core/abilities/crush-claw.ts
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

pub struct CrushClawStrategy;

impl AbilityStrategy for CrushClawStrategy {
    // port of crush-claw.ts:CrushClawStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let def_loss = by_stars(&[5.0, 10.0, 15.0, 20.0], sim[pokemon].stars, 20.0);
        let damage_factor = by_stars(&[1.0, 1.0, 2.0, 4.0], sim[pokemon].stars, 4.0);
        target.add_defense(sim, -def_loss, pokemon, 0.0, false, false);
        for _ in 0..2 {
            let d = sim[pokemon].atk * damage_factor;
            target.handle_special_damage(sim, d, AttackType::PHYSICAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CRUSH_CLAW, CrushClawStrategy);
}
