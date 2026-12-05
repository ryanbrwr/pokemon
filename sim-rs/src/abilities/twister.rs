//! port of core/abilities/twister.ts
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

pub struct TwisterStrategy;

impl AbilityStrategy for TwisterStrategy {

    // port of twister.ts:TwisterStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[40.0, 80.0, 100.0, 100.0, 100.0], sim[pokemon].stars, 100.0);
        let radius = by_stars(&[1.0, 1.0, 2.0, 3.0, 4.0], sim[pokemon].stars, 4.0);
        let cells = if radius == 1.0 {
            sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
        } else {
            sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, radius, false)
        };
        let fly_range = by_stars(&[1.0, 2.0, 3.0, 4.0, 5.0], sim[pokemon].stars, 6.0);
        for cell in cells {
            let Some(v) = cell.value else { continue };
            if sim[pokemon].team != sim[v].team {
                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                let free_cells: Vec<crate::core::board::Cell> = sim.board.get_cells_in_radius(cell.x, cell.y, fly_range, false).into_iter().filter(|c| sim.board.get_entity_on_cell(c.x, c.y).is_none()).collect();
                let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                let distances: Vec<i32> = free_cells.iter().map(|c| crate::utils::distance::distance_m(c.x, c.y, px, py)).collect();
                let max_distance = distances.iter().map(|d| *d as f64).fold(f64::NEG_INFINITY, js::max);
                let farthest: Vec<crate::core::board::Cell> = free_cells.iter().zip(distances.iter()).filter(|(_, d)| **d as f64 == max_distance).map(|(c, _)| *c).collect();
                let destination = sim.pick_random_in(&farthest);
                if let Some(dst) = destination {
                    v.move_to(sim, dst.x, dst.y, true);
                }
            } else if pokemon != v && v.has_synergy_effect(sim, Synergy::FLYING) {
                v.fly_away(sim, None, None);
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TWISTER, TwisterStrategy);
}
