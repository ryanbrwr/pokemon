//! port of core/abilities/sing.ts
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

pub struct SingStrategy;

impl AbilityStrategy for SingStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of sing.ts:SingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let p = &sim[pokemon];
        let timer = js::round(by_stars(&[2000.0, 2000.0, 2000.0, 4000.0], p.stars, 4000.0) * (1.0 + p.ap / 100.0) * if crit { p.crit_power } else { 1.0 });
        let count = by_stars(&[1.0, 2.0, 3.0, 5.0], p.stars, 5.0);
        let team = p.team;
        let mut rank: Vec<Eid> = sim.board.entities().into_iter().filter(|tg| sim[*tg].team != team).collect();
        rank.sort_by(|a, b| {
            let d = if sim[*a].team == crate::core::pokemon_entity::Team::BLUE_TEAM {
                sim[*a].position_y - sim[*b].position_y
            } else {
                sim[*b].position_y - sim[*a].position_y
            };
            d.cmp(&0)
        });
        let mut i = 0usize;
        while (i as f64) < count {
            if let Some(tg) = rank.get(i).copied() {
                status::trigger_sleep(sim, tg, timer);
            }
            i += 1;
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SING, SingStrategy);
}
