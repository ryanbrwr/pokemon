//! port of core/effects/passives.ts:PassiveEffects[Passive.SPECIAL_ATTACK]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
#[allow(unused_imports)]
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;


pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SPECIAL_ATTACK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SPECIAL_ATTACK/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            sim[entity].effects.add(EffectEnum::SPECIAL_ATTACKS);
        })
    }))]
}
