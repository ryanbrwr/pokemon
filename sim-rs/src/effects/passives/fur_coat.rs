//! port of core/effects/passives.ts:PassiveEffects[Passive.FUR_COAT] (an OnStageStartEffect: never runs in a fight)
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::FUR_COAT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![inert(sim, "passive:FUR_COAT/0", HookKind::OnStageStart, "OnStageStartEffect", Some(Origin::Passive(Passive::FUR_COAT)))]
}
