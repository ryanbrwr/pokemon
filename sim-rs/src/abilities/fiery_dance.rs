//! port of core/abilities/fiery-dance.ts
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

pub struct FieryDanceStrategy;

impl AbilityStrategy for FieryDanceStrategy {
    // port of fiery-dance.ts:FieryDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        pokemon.add_ability_power(sim, 30.0, pokemon, 0.0, false, false);
        let cfg = &crate::data::data().config["abilities"]["AbilityConfigs"]["FIERY_DANCE"];
        let charge_duration = cfg["chargeDuration"].as_f64().unwrap_or(f64::NAN);
        let flight_duration = cfg["flightDuration"].as_f64().unwrap_or(f64::NAN);
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[target].hp <= 0.0 {
                    return;
                }
                target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            },
            charge_duration + flight_duration,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FIERY_DANCE, FieryDanceStrategy);
}
