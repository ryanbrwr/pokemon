//! port of core/effects/items.ts:ItemEffects[Item.POKERUS_VIAL]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::POKERUS_VIAL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    // intentionally no item removal effect
    vec![EffectDecl::Instance(sim.singleton("item:POKERUS_VIAL/0", || {
        OnItemGainedEffect::new(None, |sim, pokemon, _item| {
            status::trigger_pokerus(sim, pokemon);
        })
    }))]
}
