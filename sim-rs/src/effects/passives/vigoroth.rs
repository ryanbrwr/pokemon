//! port of core/effects/passives.ts:PassiveEffects[Passive.VIGOROTH]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::VIGOROTH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:VIGOROTH/0", || {
        OnSpawnEffect::new(None, |sim, pkm, _player, _is_spawn| {
            sim[pkm].status.sleep = false;
            sim[pkm].effects.add(EffectEnum::IMMUNITY_SLEEP);
        })
    }))]
}
