//! port of core/abilities/sweet-scent.ts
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

pub struct SweetScentStrategy;

impl AbilityStrategy for SweetScentStrategy {
    // port of sweet-scent.ts:SweetScentStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 3.0, false);
        let sp_def_loss = by_stars(&[4.0, 6.0, 8.0, 10.0], sim[pokemon].stars, 10.0);
        let speed_loss = by_stars(&[10.0, 12.0, 15.0, 20.0], sim[pokemon].stars, 20.0);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    if sim.chance(0.3, Some(pokemon)) {
                        status::trigger_charm(sim, v, 1000.0, Some(pokemon), false);
                    }
                    v.add_special_defense(sim, -sp_def_loss, pokemon, 1.0, crit, false);
                    v.add_speed(sim, -speed_loss, pokemon, 1.0, crit, false);
                    let dodge = sim[v].dodge;
                    v.add_dodge_chance(sim, -dodge, pokemon, 0.0, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SWEET_SCENT, SweetScentStrategy);
}
