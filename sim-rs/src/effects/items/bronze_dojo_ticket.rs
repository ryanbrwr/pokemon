//! port of core/effects/items.ts:ItemEffects[Item.BRONZE_DOJO_TICKET]
//! Only out-of-fight hooks (DojoTicketOnItemDroppedEffect): kept inert so effectsSet contents match upstream.
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, HookKind, InertEffect};
use crate::enums::Item;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::BRONZE_DOJO_TICKET, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:BRONZE_DOJO_TICKET/0", || {
            Rc::new(InertEffect { kind: HookKind::OnItemDropped, class_name: "DojoTicketOnItemDroppedEffect", origin: None })
        })),
    ]
}
