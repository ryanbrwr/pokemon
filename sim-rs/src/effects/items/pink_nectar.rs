//! port of core/effects/items.ts:ItemEffects[Item.PINK_NECTAR]
//! Only out-of-fight hooks (OnItemDroppedEffect): kept inert so effectsSet contents match upstream.
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, HookKind, InertEffect};
use crate::enums::Item;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::PINK_NECTAR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:PINK_NECTAR/0", || {
            Rc::new(InertEffect { kind: HookKind::OnItemDropped, class_name: "OnItemDroppedEffect", origin: None })
        })),
    ]
}
