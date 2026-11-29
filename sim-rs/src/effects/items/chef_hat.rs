//! port of core/effects/items.ts:ItemEffects[Item.CHEF_HAT]
//! Only out-of-fight hooks (OnItemDroppedEffect, OnStageStartEffect): kept inert so effectsSet contents match upstream.
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, HookKind, InertEffect};
use crate::enums::Item;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::CHEF_HAT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:CHEF_HAT/0", || {
            Rc::new(InertEffect { kind: HookKind::OnStageStart, class_name: "OnStageStartEffect", origin: None })
        })),
        EffectDecl::Instance(sim.singleton("item:CHEF_HAT/1", || {
            Rc::new(InertEffect { kind: HookKind::OnItemDropped, class_name: "OnItemDroppedEffect", origin: None })
        })),
    ]
}
