//! port of core/abilities/aqua-ring.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board::Cell;
use crate::core::pokemon_state;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct AquaRingStrategy;

impl AbilityStrategy for AquaRingStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of aqua-ring.ts:AquaRingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let heal = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let team = sim[pokemon].team;
        if let Some((x, y)) = pokemon_state::get_most_surrounded_coordinate_available_place(sim, team) {
            pokemon.move_to(sim, x, y, false);
            let mut cells = sim.board.get_adjacent_cells(x, y, false);
            cells.push(Cell { x, y, value: sim.board.get_entity_on_cell(x, y) });
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team == sim[pokemon].team {
                        status::clear_negative_status(sim, v, Some(pokemon));
                        v.handle_heal(sim, heal, pokemon, 1.0, crit);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AQUA_RING, AquaRingStrategy);
}
