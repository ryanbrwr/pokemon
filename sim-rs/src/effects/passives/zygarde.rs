//! port of core/effects/passives.ts:PassiveEffects[Passive.ZYGARDE] (`() => new ZygardeCellsEffect()`)
use crate::core::simulation::Simulation;
use crate::effects::passives::{PassiveRegistry, ZygardeCellsEffect};
use crate::effects::EffectDecl;
use crate::enums::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::ZYGARDE, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::factory(|_sim| {
        Rc::new(ZygardeCellsEffect { interval_ms: 1000.0, timer: Cell::new(1000.0), count: Cell::new(0.0), cells_count: Rc::new(Cell::new(0.0)), max_hp_from_cells: Rc::new(Cell::new(0.0)) })
    })]
}
