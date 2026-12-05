//! port of core/effects/items.ts:ItemEffects[Item.SAFETY_GOGGLES]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::{EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SAFETY_GOGGLES, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SAFETY_GOGGLES/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.add(EffectEnum::IMMUNITY_WEATHER);
                status::trigger_rune_protect(sim, pokemon, 60000.0, Some(pokemon)); // triggerSafeguard
            })
        })),
        EffectDecl::Instance(sim.singleton("item:SAFETY_GOGGLES/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.delete(EffectEnum::IMMUNITY_WEATHER);
                sim[pokemon].status.rune_protect_cooldown = 0.0; // safeguardCooldown
            })
        })),
    ]
}
