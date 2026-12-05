//! port of core/abilities/flying-press.ts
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

pub struct FlyingPressStrategy;

impl AbilityStrategy for FlyingPressStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of flying-press.ts:FlyingPressStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let destination = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        if let Some(destination) = destination {
            pokemon.skydive_to(sim, destination.x, destination.y);
            // broadcastAbility after 500ms dropped (visual), but the command is kept
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim: &mut Simulation| {}, 500.0));
            let dt = destination.target;
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    if sim[dt].hp > 0.0 {
                        let damage_multiplier = by_stars(&[0.5, 0.5, 0.5, 0.7, 1.0], sim[pokemon].stars, 1.0);
                        let damage = damage_multiplier * sim[pokemon].max_hp;
                        dt.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                },
                1000.0,
            );
            sim[pokemon].commands.push(cmd);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FLYING_PRESS, FlyingPressStrategy);
}
