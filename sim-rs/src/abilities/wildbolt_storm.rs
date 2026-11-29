//! port of core/abilities/wildbolt-storm.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct WildboltStormStrategy;

impl AbilityStrategy for WildboltStormStrategy {
    // port of wildbolt-storm.ts:WildboltStormStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[45.0, 60.0, 75.0, 150.0], sim[pokemon].stars, 150.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_paralysis(sim, v, 4000.0, Some(pokemon), false);
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        });
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WILDBOLT_STORM, WildboltStormStrategy);
}
