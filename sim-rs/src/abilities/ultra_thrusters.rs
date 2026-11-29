//! port of core/abilities/ultra-thrusters.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct UltraThrustersStrategy;

impl AbilityStrategy for UltraThrustersStrategy {

    // port of ultra-thrusters.ts:UltraThrustersStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_burn(sim, v, 2000.0, Some(pokemon));
                }
            }
        }
        // move to backline
        let corner = sim.board.get_teleportation_cell(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team));
        if let Some(corner) = corner {
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            let o = crate::core::board::orientation(sim, corner.x, corner.y, px, py, pokemon, target);
            sim[pokemon].orientation = o;
            pokemon.move_to(sim, corner.x, corner.y, false);
            pokemon.reset_cooldown(sim, 600.0, None);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ULTRA_THRUSTERS, UltraThrustersStrategy);
}
