//! port of core/effects/passives.ts:PassiveEffects[Passive.MEGA_SABLEYE]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::MEGA_SABLEYE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:MEGA_SABLEYE/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| status::trigger_rune_protect(sim, entity, 60000.0, Some(entity)))
    }))]
}
