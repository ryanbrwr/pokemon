//! port of core/abilities/tectonic-rage.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;
use crate::utils::distance::distance_c;

pub struct TectonicRageStrategy;

impl AbilityStrategy for TectonicRageStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of tectonic-rage.ts:TectonicRageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage_edge = by_stars(&[30.0, 40.0, 50.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
        let damage_center = by_stars(&[50.0, 100.0, 150.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let (ex, ey) = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team)
            .unwrap_or((sim[pokemon].target_x, sim[pokemon].target_y));

        let board_player = sim.blue_player;

        let cells_hit: Vec<(crate::core::board::Cell, i32)> =
            sim.board.get_cells_in_radius(ex, ey, 4.0, true).into_iter().map(|c| (c, distance_c(ex, ey, c.x, c.y))).collect();

        for (cell, distance_to_epicenter) in cells_hit.iter() {
            if *distance_to_epicenter >= 2 {
                // edge damage
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        let index = (cell.y * BOARD_WIDTH + cell.x) as usize;
                        let fully_dug_hole = board_player.map(|p| sim.players[p].ground_holes.get(index).copied() == Some(5.0)).unwrap_or(false);
                        v.handle_special_damage(sim, js::round(damage_edge * if fully_dug_hole { 1.3 } else { 1.0 }), AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
        }

        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                for (cell, distance_to_epicenter) in cells_hit.iter() {
                    if *distance_to_epicenter < 2 {
                        // epicenter damage
                        if let Some(v) = cell.value {
                            if sim[v].team != sim[pokemon].team {
                                v.handle_special_damage(sim, damage_center, AttackType::SPECIAL, Some(pokemon), crit, true);
                                status::trigger_burn(sim, v, 5000.0, Some(pokemon));
                            }
                        }
                    }
                }
            },
            1000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TECTONIC_RAGE, TectonicRageStrategy);
}
