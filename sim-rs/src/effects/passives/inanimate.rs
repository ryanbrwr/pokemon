//! port of core/effects/passives.ts:PassiveEffects[Passive.INANIMATE]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
#[allow(unused_imports)]
use crate::effects::{EffectDecl, OnSpawnEffect, Origin};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::INANIMATE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:INANIMATE/0", || {
        OnSpawnEffect::new(Some(Origin::Passive(Passive::INANIMATE)), |sim, entity, _player, _is_spawn| {
            sim[entity].status.tree = true;
            status::trigger_rune_protect(sim, entity, 30000.0, Some(entity));
            entity.to_idle_state(sim);
        })
    }))]
}
