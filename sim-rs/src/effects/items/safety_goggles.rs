//! port of core/effects/items.ts:ItemEffects[Item.SAFETY_GOGGLES]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemRemovedEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SAFETY_GOGGLES, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SAFETY_GOGGLES/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                status::trigger_rune_protect(sim, pokemon, 60000.0, Some(pokemon));
            })
        })),
        EffectDecl::Instance(sim.singleton("item:SAFETY_GOGGLES/1", || {
            OnItemRemovedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].status.rune_protect_cooldown = 0.0;
            })
        })),
    ]
}
