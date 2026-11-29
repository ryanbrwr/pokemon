//! port of core/abilities/aura-sphere.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct AuraSphereStrategy;

impl AbilityStrategy for AuraSphereStrategy {
    // port of aura-sphere.ts:AuraSphereStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_silence(sim, v, 3000.0, Some(pokemon));
                }
            }
        });
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AURASPHERE, AuraSphereStrategy);
}
