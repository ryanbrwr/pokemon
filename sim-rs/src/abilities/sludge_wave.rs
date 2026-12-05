//! port of core/abilities/sludge-wave.ts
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

pub struct SludgeWaveStrategy;

impl AbilityStrategy for SludgeWaveStrategy {

    // port of sludge-wave.ts:SludgeWaveStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let p = &sim[pokemon];
        let duration = js::round(by_stars(&[2000.0, 3000.0, 4000.0, 8000.0, 15000.0], p.stars, 15000.0) * (1.0 + p.ap / 100.0) * if crit { p.crit_power } else { 1.0 });
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0, 150.0], p.stars, 150.0);
        let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, true);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_poison(sim, v, duration, Some(pokemon));
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SLUDGE_WAVE, SludgeWaveStrategy);
}
