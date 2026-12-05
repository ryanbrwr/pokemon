//! port of core/abilities/psycho-cut.ts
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

pub struct PsychoCutStrategy;

impl AbilityStrategy for PsychoCutStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of psycho-cut.ts:PsychoCutStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        crate::core::board::effect_in_orientation(sim, pokemon, Ok(target), None, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    for _ in 0..3 {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
        });
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYCHO_CUT, PsychoCutStrategy);
}
