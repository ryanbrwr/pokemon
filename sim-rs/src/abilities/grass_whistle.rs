//! port of core/abilities/grass-whistle.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct GrassWhistleStrategy;

impl AbilityStrategy for GrassWhistleStrategy {
    // port of grass-whistle.ts:GrassWhistleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let mut n = by_stars(&[1.0, 2.0, 4.0, 8.0], sim[pokemon].stars, 8.0);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team && n > 0.0 {
                        status::trigger_sleep(sim, tg, 2000.0);
                        n -= 1.0;
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GRASS_WHISTLE, GrassWhistleStrategy);
}
