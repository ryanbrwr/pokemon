//! port of core/abilities/twin-beam.ts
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

pub struct TwinBeamStrategy;

fn beam(sim: &mut Simulation, pokemon: Eid, to: Eid, damage: f64, crit: bool) {
    board::effect_in_line(sim, pokemon, to, |sim, cell| {
        if let Some(v) = cell.value {
            if sim[v].team != sim[pokemon].team {
                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            }
        }
    });
}

impl AbilityStrategy for TwinBeamStrategy {
    // port of twin-beam.ts:TwinBeamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        if let Some(farthest_target) = pokemon_state::get_farthest_target(sim, pokemon, None) {
            beam(sim, pokemon, farthest_target, damage, crit);
            if let Some(opposite) = pokemon_state::get_farthest_target(sim, farthest_target, Some(pokemon)) {
                beam(sim, pokemon, opposite, damage, crit);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TWIN_BEAM, TwinBeamStrategy);
}
