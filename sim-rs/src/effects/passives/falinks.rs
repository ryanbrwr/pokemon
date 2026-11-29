//! port of core/effects/passives.ts:PassiveEffects[Passive.FALINKS] (`() => new FalinksFormationEffect()`)
use crate::core::simulation::Simulation;
use crate::effects::passives::{FalinksFormationEffect, PassiveRegistry};
use crate::effects::EffectDecl;
use crate::enums::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::FALINKS, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::factory(|_sim| Rc::new(FalinksFormationEffect { stacks: Cell::new(0.0) }))]
}
