//! port of core/effects/passives.ts:PassiveEffects[Passive.PRIMEAPE]
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_primeape_stack, PassiveRegistry};
use crate::effects::{EffectDecl, OnDeathEffect, OnResurrectingEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::PRIMEAPE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:PRIMEAPE/0", || OnResurrectingEffect::new(Some(Origin::Passive(Passive::PRIMEAPE)), add_primeape_stack))),
        EffectDecl::Instance(sim.singleton("passive:PRIMEAPE/1", || OnDeathEffect::new(Some(Origin::Passive(Passive::PRIMEAPE)), add_primeape_stack))),
    ]
}
