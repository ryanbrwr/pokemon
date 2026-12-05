//! port of core/abilities/substitute.ts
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

pub struct SubstituteStrategy;

impl AbilityStrategy for SubstituteStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of substitute.ts:SubstituteStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let x = sim[pokemon].position_x;
        let y = sim[pokemon].position_y;
        let team = sim[pokemon].team;
        let coord = sim.get_closest_free_cell_to(x, y, team);
        if let Some((cx, cy)) = coord {
            let substitute = crate::models::pokemon_factory::create_pokemon_from_name(sim, Pkm::SUBSTITUTE);
            let p = &sim[pokemon];
            let bonus_hp = js::round(by_stars(&[0.5, 0.5, 0.5, 1.0, 1.5], p.stars, 1.5) * p.max_hp * (1.0 + p.ap / 100.0) * if crit { p.crit_power } else { 1.0 });
            sim[substitute].add_max_hp(bonus_hp);
            pokemon.move_to(sim, cx, cy, false);
            sim.add_pokemon(substitute, x, y, team, true, false);
            retarget_to_model(sim, pokemon);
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
    r.add(Ability::SUBSTITUTE, SubstituteStrategy);
}
