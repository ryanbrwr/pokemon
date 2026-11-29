//! port of core/abilities/spite.ts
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

pub struct SpiteStrategy;

impl AbilityStrategy for SpiteStrategy {

    // port of spite.ts:SpiteStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let pp_drain = by_stars(&[20.0, 40.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
        // Drain PP from target
        target.add_pp(sim, -pp_drain, pokemon, 1.0, crit);
        let team = sim[pokemon].team;
        let adjacent_allies: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == team)
            .collect();
        let n = adjacent_allies.len() as f64;
        for ally in adjacent_allies {
            ally.add_pp(sim, pp_drain / n, pokemon, 1.0, crit);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPITE, SpiteStrategy);
}
