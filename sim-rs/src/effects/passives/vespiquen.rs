//! port of core/effects/passives.ts:PassiveEffects[Passive.VESPIQUEN] (hooks that never run in a fight)
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::VESPIQUEN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        inert(sim, "passive:VESPIQUEN/0", HookKind::OnChangePosition, "OnChangePositionEffect", None),
    ]
}
