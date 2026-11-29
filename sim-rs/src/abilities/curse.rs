//! port of core/abilities/curse.ts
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

pub struct CurseStrategy;

impl AbilityStrategy for CurseStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of curse.ts:CurseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team != team).collect();
        let highest_hp = enemies.iter().map(|p| sim[*p].max_hp).fold(f64::NEG_INFINITY, js::max);
        let with_highest: Vec<Eid> = enemies.iter().copied().filter(|p| sim[*p].max_hp == highest_hp).collect();
        let cursed_enemy = sim.pick_random_in(&with_highest);
        if let Some(cursed_enemy) = cursed_enemy {
            let factor = 0.2;
            let p = &sim[pokemon];
            let curse_delay = js::at_least(
                0.0,
                by_stars(&[8000.0, 5000.0, 3000.0, 1000.0], p.stars, 1000.0)
                    * (1.0 - (factor * p.ap) / 100.0)
                    * if crit { 1.0 - (p.crit_power - 1.0) * factor } else { 1.0 },
            );
            status::trigger_curse(sim, cursed_enemy, curse_delay);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CURSE, CurseStrategy);
}
