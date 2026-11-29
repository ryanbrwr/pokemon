//! port of core/effects/passives.ts:PassiveEffects[Passive.NAGANADEL] ([PoipoleOnKillEffect])
use crate::core::simulation::Simulation;
use crate::effects::passives::{poipole_on_kill_effect, PassiveRegistry};
use crate::effects::EffectDecl;
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::NAGANADEL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(poipole_on_kill_effect(sim))]
}
