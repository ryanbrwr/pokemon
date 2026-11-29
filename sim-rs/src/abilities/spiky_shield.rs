//! port of core/abilities/spiky-shield.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;
use crate::utils::orientation::ORIENTATION_ARRAY;

pub struct SpikyShieldStrategy;

impl AbilityStrategy for SpikyShieldStrategy {
    // port of spiky-shield.ts:SpikyShieldStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let should_trigger_spike_animation = sim[pokemon].status.spike_armor;
        default_process(sim, pokemon, target, crit, !should_trigger_spike_animation);
        let Some(target) = target else { return };
        let def_multiplier = by_stars(&[0.6, 0.8, 1.0, 2.0], sim[pokemon].stars, 2.0);
        let def_damage = js::round(def_multiplier * sim[pokemon].def);
        target.handle_special_damage(sim, def_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if sim[pokemon].status.spike_armor {
            let damage = by_stars(&[30.0, 30.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
            for orientation in ORIENTATION_ARRAY {
                board::effect_in_orientation(sim, pokemon, Err(orientation), None, |sim, cell| {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                });
            }
        }
        let duration = by_stars(&[3000.0, 5000.0, 10000.0, 10000.0], sim[pokemon].stars, 10000.0);
        status::trigger_spike_armor(sim, pokemon, duration);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPIKY_SHIELD, SpikyShieldStrategy);
}
