//! port of core/abilities/core-enforcer.ts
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

pub struct CoreEnforcerStrategy;

impl AbilityStrategy for CoreEnforcerStrategy {
    // port of core-enforcer.ts:CoreEnforcerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        let cells_hit: Vec<_> = sim.board.get_adjacent_cells(tx, ty, true).into_iter().filter(|cell| cell.y != ty || cell.x == tx).collect(); // Z shape
        let damage = by_stars(&[20.0, 40.0, 60.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        for cell in cells_hit {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_silence(sim, v, 3000.0, None);
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CORE_ENFORCER, CoreEnforcerStrategy);
}
