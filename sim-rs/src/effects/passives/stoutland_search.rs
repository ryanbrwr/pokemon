//! port of core/effects/passives.ts:PassiveEffects[Passive.STOUTLAND_SEARCH] (hooks that never run in a fight)
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::STOUTLAND_SEARCH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        inert(sim, "passive:STOUTLAND_SEARCH/0", HookKind::OnChangePosition, "OnChangePositionEffect", None),
    ]
}
