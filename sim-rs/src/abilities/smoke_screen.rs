//! port of core/abilities/smoke-screen.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::core::pokemon_entity::Team;
use crate::core::pokemon_state;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;

pub struct SmokeScreenStrategy;

impl AbilityStrategy for SmokeScreenStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of smoke-screen.ts:SmokeScreenStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        if let Some((mx, my)) = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team) {
            pokemon.move_to(sim, mx, my, false);
            let back_row = if my <= 2 { 0 } else { 5 };
            let mid_row = if my <= 2 { 1 } else { 4 };
            let front_row = if my <= 2 { 2 } else { 3 };
            let mut chosen_row_for_smoke = front_row;
            let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        if cell.y == back_row {
                            chosen_row_for_smoke = back_row;
                        }
                        if cell.y == mid_row && chosen_row_for_smoke != back_row {
                            chosen_row_for_smoke = mid_row;
                        }
                    }
                }
            }
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            let (rows, cols) = (sim.board.rows, sim.board.columns);
            let smoke_cells: Vec<(i32, i32)> = [(px - 1, chosen_row_for_smoke), (px, chosen_row_for_smoke), (px + 1, chosen_row_for_smoke)]
                .into_iter()
                .filter(|&(x, y)| y >= 0 && y < rows && x >= 0 && x < cols && !(x == px && y == py))
                .collect();
            for (x, y) in smoke_cells {
                board::add_board_effect(sim, x, y, EffectEnum::SMOKE);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SMOKE_SCREEN, SmokeScreenStrategy);
}
