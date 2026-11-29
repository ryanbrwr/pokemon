//! port of core/abilities/slash.ts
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

pub struct SlashStrategy;

impl AbilityStrategy for SlashStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of slash.ts:SlashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, _crit: bool, prevent: bool) {
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let increased_crit = by_stars(&[30.0, 60.0, 90.0, 100.0], sim[pokemon].stars, 100.0);
        let p = (sim[pokemon].crit_chance + increased_crit) / 100.0;
        let crit = sim.chance(p, Some(pokemon)); // can crit by default with increased crit chance
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SLASH, SlashStrategy);
}
