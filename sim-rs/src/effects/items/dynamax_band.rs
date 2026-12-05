//! port of core/effects/items.ts:ItemEffects[Item.DYNAMAX_BAND]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::DYNAMAX_BAND, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:DYNAMAX_BAND/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                let v = 2.0 * sim[pokemon].base_hp;
                pokemon.add_max_hp(sim, v, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:DYNAMAX_BAND/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                let v = -2.0 * sim[pokemon].base_hp;
                pokemon.add_max_hp(sim, v, pokemon, 0.0, false, false);
            })
        })),
    ]
}
