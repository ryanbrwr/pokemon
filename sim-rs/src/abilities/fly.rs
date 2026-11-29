//! port of core/abilities/fly.ts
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

pub struct FlyStrategy;

impl AbilityStrategy for FlyStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of fly.ts:FlyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let destination = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        if let Some(d) = destination {
            status::trigger_protect(sim, pokemon, 2000.0);
            pokemon.skydive_to(sim, d.x, d.y);
            // FLYING_SKYDIVE broadcast (visual only) — keep the command slot
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim| {}, 500.0));
            let dt = d.target;
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    if sim[dt].hp > 0.0 {
                        let damage_multiplier = by_stars(&[4.0, 4.0, 4.0, 8.0], sim[pokemon].stars, 8.0);
                        let damage = damage_multiplier * sim[pokemon].atk;
                        dt.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                },
                1000.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FLY, FlyStrategy);
}
