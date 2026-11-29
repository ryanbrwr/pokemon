//! port of core/effects/passives.ts:PassiveEffects[Passive.SLOW_START]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect, OnSpawnEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SLOW_START, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:SLOW_START/0", || {
            OnSpawnEffect::new(None, |sim, pokemon, _player, _is_spawn| pokemon.add_speed(sim, -30.0, pokemon, 0.0, false, false))
        })),
        EffectDecl::Instance(sim.singleton("passive:SLOW_START/1", || {
            OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
                if sim[pokemon].count.ult == 1.0 {
                    pokemon.add_speed(sim, 30.0, pokemon, 0.0, false, false);
                    pokemon.add_attack(sim, 10.0, pokemon, 0.0, false, false);
                }
            })
        })),
    ]
}
