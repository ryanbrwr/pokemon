//! port of core/effects/items.ts:ItemEffects[Item.MAX_REVIVE]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::MAX_REVIVE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:MAX_REVIVE/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                status::add_resurrection(sim, pokemon);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:MAX_REVIVE/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].status.resurrection = false;
            })
        })),
    ]
}
