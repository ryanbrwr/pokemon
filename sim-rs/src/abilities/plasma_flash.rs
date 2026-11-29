//! port of core/abilities/plasma-flash.ts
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

pub struct PlasmaFlashStrategy;

impl AbilityStrategy for PlasmaFlashStrategy {
    // port of plasma-flash.ts:PlasmaFlashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[5.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let flash_count = 4.0 + sim[pokemon].count.ult;
        let mut i = 0.0;
        while i < flash_count {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                100.0 * i,
            ));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PLASMA_FLASH, PlasmaFlashStrategy);
}
