//! port of core/effects/passives.ts:PassiveEffects[Passive.DRY_SKIN]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
#[allow(unused_imports)]
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;
use crate::effects::passives::periodic;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::DRY_SKIN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:DRY_SKIN/0", || {
        OnSpawnEffect::new(Some(Origin::Passive(Passive::DRY_SKIN)), |sim, entity, _player, _is_spawn| {
            let w = sim.weather;
            if w == Weather::RAIN || w == Weather::DROUGHT {
                let e = periodic("DrySkinPeriodicEffect", Some(Origin::Passive(Passive::DRY_SKIN)), 1000.0, |sim, pokemon, _this| {
                    if sim.weather == Weather::RAIN {
                        pokemon.handle_heal(sim, 8.0, pokemon, 0.0, false);
                    } else if sim.weather == Weather::DROUGHT {
                        pokemon.handle_special_damage(sim, 8.0, AttackType::TRUE, Some(pokemon), false, false);
                    }
                });
                sim[entity].effects_set.add(e);
            } else if w == Weather::SANDSTORM {
                entity.add_dodge_chance(sim, 0.25, entity, 0.0, false);
            } else if w == Weather::ZENITH {
                entity.add_ability_power(sim, 50.0, entity, 0.0, false, false);
            }
        })
    }))]
}
