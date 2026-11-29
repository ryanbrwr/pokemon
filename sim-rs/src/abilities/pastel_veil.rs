//! port of core/abilities/pastel-veil.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct PastelVeilStrategy;

impl AbilityStrategy for PastelVeilStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of pastel-veil.ts:PastelVeilStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let shield = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let farthest = board::get_farthest_target_coordinate_available_place(sim, pokemon, true);
        let mut allies_hit: Vec<Eid> = vec![]; // Set<PokemonEntity>
        if let Some(f) = farthest {
            let cells = sim.board.get_cells_between(sim[pokemon].position_x, sim[pokemon].position_y, f.x, f.y);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[v].team == sim[pokemon].team && !allies_hit.contains(&v) {
                        allies_hit.push(v);
                    }
                }
            }
            pokemon.move_to(sim, f.x, f.y, false);
        }
        if allies_hit.is_empty() {
            allies_hit.push(pokemon); // guarantee at least the user is hit
        }
        for ally in allies_hit {
            status::clear_negative_status(sim, ally, Some(pokemon));
            ally.add_shield(sim, shield, pokemon, 1.0, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PASTEL_VEIL, PastelVeilStrategy);
}
