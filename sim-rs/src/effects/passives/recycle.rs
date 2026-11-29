//! port of core/effects/passives.ts:PassiveEffects[Passive.RECYCLE] (hooks that never run in a fight)
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::RECYCLE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        inert(sim, "passive:RECYCLE/0", HookKind::OnItemDropped, "OnItemDroppedEffect", None),
    ]
}
