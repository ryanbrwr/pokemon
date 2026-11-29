//! port of core/effects/passives.ts:PassiveEffects[Passive.AQUA_VEIL]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
#[allow(unused_imports)]
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::AQUA_VEIL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:AQUA_VEIL/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            if sim.weather == Weather::RAIN {
                status::trigger_rune_protect(sim, entity, 60000.0, Some(entity));
            }
        })
    }))]
}
