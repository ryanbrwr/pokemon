//! port of core/effects/passives.ts:PassiveEffects[Passive.PILLAR] (hooks that never run in a fight)
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::PILLAR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        inert(sim, "passive:PILLAR/0", HookKind::OnChangePosition, "OnChangePositionEffect", None),
        inert(sim, "passive:PILLAR/1", HookKind::OnEvolution, "OnEvolutionEffect", None),
    ]
}
