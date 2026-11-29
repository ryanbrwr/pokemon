//! port of core/effects/items.ts:ItemEffects[Item.SOOTHE_BELL]
//! Only out-of-fight hooks (OnItemDroppedEffect): kept inert so effectsSet contents match upstream.
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, HookKind, InertEffect};
use crate::enums::Item;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SOOTHE_BELL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SOOTHE_BELL/0", || {
            Rc::new(InertEffect { kind: HookKind::OnItemDropped, class_name: "OnItemDroppedEffect", origin: None })
        })),
    ]
}
