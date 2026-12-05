//! port of core/abilities/shockwave.ts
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

pub struct ShockwaveStrategy;

impl AbilityStrategy for ShockwaveStrategy {
    // port of shockwave.ts:ShockwaveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let range = 2.0 + if sim[pokemon].status.electric_field { 1.0 } else { 0.0 };
        let damage_reduction_per_tile = 0.2;
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, range, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let distance = crate::utils::distance::distance_c(sim[pokemon].position_x, sim[pokemon].position_y, cell.x, cell.y) as f64 - 1.0;
                    let damage_multiplier = 1.0 - damage_reduction_per_tile * distance;
                    v.handle_special_damage(sim, js::round(damage * damage_multiplier), AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHOCKWAVE, ShockwaveStrategy);
}
