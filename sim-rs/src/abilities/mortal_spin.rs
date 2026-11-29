//! port of core/abilities/mortal-spin.ts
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

pub struct MortalSpinStrategy;

impl AbilityStrategy for MortalSpinStrategy {

    // port of mortal-spin.ts:MortalSpinStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let poison_duration = by_stars(&[4000.0, 4000.0, 8000.0, 16000.0], sim[pokemon].stars, 16000.0);
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            let Some(ability_target) = cell.value else { continue };
            if sim[ability_target].team == sim[pokemon].team {
                continue;
            }
            let enemy_target = sim.board.get_entity_on_cell(sim[ability_target].target_x, sim[ability_target].target_y);
            if enemy_target == Some(pokemon) {
                ability_target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                status::trigger_poison(sim, ability_target, poison_duration, Some(pokemon));
                // Push targets back 1 tile
                let mut new_y = -1;
                let (ax, ay) = (sim[ability_target].position_x, sim[ability_target].position_y);
                if sim[pokemon].team == crate::core::pokemon_entity::Team::BLUE_TEAM && ay + 1 < crate::core::simulation::BOARD_HEIGHT {
                    new_y = ay + 1;
                } else if ay - 1 > 0 {
                    new_y = ay - 1;
                }
                if new_y != -1 && sim.board.get_entity_on_cell(ax, ay + 1).is_none() {
                    ability_target.move_to(sim, ax, new_y, true);
                    sim[ability_target].cooldown = 500.0;
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MORTAL_SPIN, MortalSpinStrategy);
}
