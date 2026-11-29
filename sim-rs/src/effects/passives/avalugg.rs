//! port of core/effects/passives.ts:PassiveEffects[Passive.AVALUGG] (`() => new BergmiteOnBackEffect()`)
use crate::core::simulation::Simulation;
use crate::effects::passives::{BergmiteOnBackEffect, PassiveRegistry};
use crate::effects::EffectDecl;
use crate::enums::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::AVALUGG, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::factory(|_sim| Rc::new(BergmiteOnBackEffect { stacks: Cell::new(0.0) }))]
}
