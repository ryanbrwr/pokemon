//! port of core/abilities/supercell-slam.ts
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

pub struct SupercellSlamStrategy;

impl AbilityStrategy for SupercellSlamStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of supercell-slam.ts:SupercellSlamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let shield = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        use crate::core::pokemon_entity::Team;
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let most_surrounded = crate::core::pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        if let Some((mx, my)) = most_surrounded {
            pokemon.move_to(sim, mx, my, false);
            let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SUPERCELL_SLAM, SupercellSlamStrategy);
}
