//! port of core/effects/passives.ts:PassiveEffects[Passive.SOUL_HEART]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnKillEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SOUL_HEART, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:SOUL_HEART/0", || {
        OnKillEffect::new(None, |sim, args| {
            let attacker = args.attacker;
            attacker.add_pp(sim, 10.0, attacker, 0.0, false);
            attacker.add_ability_power(sim, 10.0, attacker, 0.0, false, false);
        })
    }))]
}
