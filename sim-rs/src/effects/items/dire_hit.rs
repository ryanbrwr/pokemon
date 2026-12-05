//! port of core/effects/items.ts:ItemEffects[Item.DIRE_HIT]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::DIRE_HIT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:DIRE_HIT/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                status::trigger_poison(sim, pokemon, 300000.0, Some(pokemon));
            })
        })),
        EffectDecl::Instance(sim.singleton("item:DIRE_HIT/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].status.poison_cooldown = 0.0;
            })
        })),
    ]
}
