//! port of core/effects/items.ts:ItemEffects[Item.HEAVY_DUTY_BOOTS]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::HEAVY_DUTY_BOOTS, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:HEAVY_DUTY_BOOTS/0", || {
        OnItemGainedEffect::new(None, |sim, pokemon, _item| {
            sim[pokemon].effects.add(EffectEnum::IMMUNITY_LOCKED);
        })
    }))]
}
