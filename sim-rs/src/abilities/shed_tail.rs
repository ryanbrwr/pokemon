//! port of core/abilities/shed-tail.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct ShedTailStrategy;

impl AbilityStrategy for ShedTailStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shed-tail.ts:ShedTailStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let x = sim[pokemon].position_x;
        let y = sim[pokemon].position_y;
        let team = sim[pokemon].team;
        let mut allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|c| sim[*c].team == team).collect();
        allies.sort_by(|a, b| {
            let d = sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let lowest_health_ally = allies.first().copied();
        if let Some(ally) = lowest_health_ally {
            let shield = by_stars(&[40.0, 60.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
            ally.add_shield(sim, shield, pokemon, 1.0, crit);
            let coord = sim.get_closest_free_cell_to_pokemon_entity(ally, None);
            if let Some((cx, cy)) = coord {
                let substitute = crate::models::pokemon_factory::create_pokemon_from_name(sim, Pkm::SUBSTITUTE);
                pokemon.move_to(sim, cx, cy, false);
                sim.add_pokemon(substitute, x, y, team, true, false);
                retarget_to_model(sim, pokemon);
            }
        }
    }
}

/// `for (const p of board.cells.filter((p) => p?.targetEntityId === pokemon.id)) p.targetEntityId = substitute.id`
/// `substitute` is the board model (`Pokemon`), whose id matches no entity: every lookup of the new
/// `targetEntityId` (team maps, `=== entity.id`) fails exactly like an empty target, so it is `None`.
fn retarget_to_model(sim: &mut Simulation, pokemon: Eid) {
    let chasers: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].target_entity_id == Some(pokemon)).collect();
    for p in chasers {
        sim[p].target_entity_id = None;
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHED_TAIL, ShedTailStrategy);
}
