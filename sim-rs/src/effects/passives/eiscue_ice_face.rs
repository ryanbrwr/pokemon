//! port of core/effects/passives.ts:PassiveEffects[Passive.EISCUE_ICE_FACE]
use crate::core::simulation::Simulation;
use crate::effects::passives::{transform_to_noice, PassiveRegistry};
use crate::effects::{EffectDecl, OnShieldDepletedEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::EISCUE_ICE_FACE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:EISCUE_ICE_FACE/0", || OnShieldDepletedEffect::new(None, |sim, args| transform_to_noice(sim, args.pokemon))))]
}
