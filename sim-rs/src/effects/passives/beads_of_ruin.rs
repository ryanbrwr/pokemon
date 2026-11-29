//! port of core/effects/passives.ts:PassiveEffects[Passive.BEADS_OF_RUIN]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnHitEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::BEADS_OF_RUIN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:BEADS_OF_RUIN/0", || {
        OnHitEffect::new(None, |sim, args| {
            args.target.add_special_defense(sim, -1.0, args.attacker, 0.0, false, false);
        })
    }))]
}
