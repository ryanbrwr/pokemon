//! port of core/effects/passives.ts:PassiveEffects[Passive.SPOT_PANDA]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::{EffectEnum, Passive};

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SPOT_PANDA, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SPOT_PANDA/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            sim[entity].status.confusion = false;
            sim[entity].effects.add(EffectEnum::IMMUNITY_CONFUSION);
        })
    }))]
}
