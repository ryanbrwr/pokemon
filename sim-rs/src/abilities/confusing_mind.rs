//! port of core/abilities/confusing-mind.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::pokemon_entity::Team;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct ConfusingMindStrategy;

impl AbilityStrategy for ConfusingMindStrategy {
    // port of confusing-mind.ts:ConfusingMindStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let mut rank: Vec<Eid> = vec![];
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team {
                        rank.push(tg);
                    }
                }
            }
        }
        rank.sort_by(|a, b| {
            if sim[*a].team == Team::BLUE_TEAM {
                sim[*a].position_y.cmp(&sim[*b].position_y)
            } else {
                sim[*b].position_y.cmp(&sim[*a].position_y)
            }
        });
        let duration = 3000.0;
        let count = by_stars(&[1.0, 2.0, 3.0, 5.0], sim[pokemon].stars, 5.0);
        let mut i = 0usize;
        while (i as f64) < count {
            if let Some(&target_confused) = rank.get(i) {
                status::trigger_confusion(sim, target_confused, duration, Some(pokemon), true);
            }
            i += 1;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CONFUSING_MIND, ConfusingMindStrategy);
}
