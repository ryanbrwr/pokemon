//! port of core/effects/items.ts:ItemEffects[Item.SACRED_ASH]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemRemovedEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SACRED_ASH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SACRED_ASH/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                status::add_resurrection(sim, pokemon);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:SACRED_ASH/1", || {
            OnItemRemovedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].status.resurrection = false;
            })
        })),
    ]
}
