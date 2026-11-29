//! port of core/effects/items.ts:ItemEffects[Item.SUPER_ROD]
//! Only out-of-fight hooks (FishingRodEffect): kept inert so effectsSet contents match upstream.
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, HookKind, InertEffect};
use crate::enums::Item;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SUPER_ROD, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SUPER_ROD/0", || {
            Rc::new(InertEffect { kind: HookKind::OnStageStart, class_name: "FishingRodEffect", origin: None })
        })),
    ]
}
