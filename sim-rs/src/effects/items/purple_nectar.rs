//! port of core/effects/items.ts:ItemEffects[Item.PURPLE_NECTAR]
//! Only out-of-fight hooks (OnItemDroppedEffect): kept inert so effectsSet contents match upstream.
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, HookKind, InertEffect};
use crate::enums::Item;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::PURPLE_NECTAR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:PURPLE_NECTAR/0", || {
            Rc::new(InertEffect { kind: HookKind::OnItemDropped, class_name: "OnItemDroppedEffect", origin: None })
        })),
    ]
}
