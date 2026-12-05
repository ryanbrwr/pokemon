//! port of core/abilities/disable.ts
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

pub struct DisableStrategy;

impl AbilityStrategy for DisableStrategy {
    // port of disable.ts:DisableStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[12.0, 25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let duration = by_stars(&[2000.0, 3000.0, 4000.0, 8000.0, 15000.0], sim[pokemon].stars, 15000.0);
        let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, true);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_silence(sim, v, duration, Some(pokemon));
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DISABLE, DisableStrategy);
}
