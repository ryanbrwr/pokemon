//! port of core/abilities/searing-shot.ts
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

pub struct SearingShotStrategy;


impl AbilityStrategy for SearingShotStrategy {
    // port of searing-shot.ts:SearingShotStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let burn_duration = by_stars(&[3000.0, 3000.0, 3000.0, 6000.0], sim[pokemon].stars, 6000.0);
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_burn_on(sim, v, target, burn_duration, Some(pokemon));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SEARING_SHOT, SearingShotStrategy);
}
