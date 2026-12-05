//! port of core/effects/items.ts:ItemEffects[Item.XRAY_VISION]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::XRAY_VISION, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:XRAY_VISION/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.add(EffectEnum::IMMUNITY_SLEEP);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:XRAY_VISION/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.delete(EffectEnum::IMMUNITY_SLEEP);
            })
        })),
    ]
}
