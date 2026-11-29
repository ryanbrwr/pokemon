//! port of core/effects/passives.ts:PassiveEffects[Passive.ORTHWORM] (hooks that never run in a fight)
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::ORTHWORM, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        inert(sim, "passive:ORTHWORM/0", HookKind::OnGroundDigging, "OnGroundDiggingEffect", None),
    ]
}
