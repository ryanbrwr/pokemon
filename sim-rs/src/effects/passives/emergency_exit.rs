//! port of core/effects/passives.ts:PassiveEffects[Passive.EMERGENCY_EXIT]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
#[allow(unused_imports)]
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;


pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::EMERGENCY_EXIT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:EMERGENCY_EXIT/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            let v = sim[entity].max_pp;
            entity.add_pp(sim, v, entity, 0.0, false);
        })
    }))]
}
