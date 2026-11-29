//! port of core/effects/passives.ts:PassiveEffects[Passive.BEAST_BOOST_ATK]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnKillEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::BEAST_BOOST_ATK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:BEAST_BOOST_ATK/0", || {
        OnKillEffect::new(None, |sim, args| {
            let attacker = args.attacker;
            attacker.add_attack(sim, 5.0, attacker, 0.0, false, false);
        })
    }))]
}
