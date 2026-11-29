//! port of core/effects/passives.ts:PassiveEffects[Passive.ACCELERATION] (`() => new AccelerationEffect()`)
use crate::core::simulation::Simulation;
use crate::effects::passives::{AccelerationEffect, PassiveRegistry};
use crate::effects::EffectDecl;
use crate::enums::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::ACCELERATION, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::factory(|_sim| Rc::new(AccelerationEffect { acceleration_stacks: Cell::new(0.0) }))]
}
