//! port of core/effects/items.ts:ItemEffects[Item.UTILITY_UMBRELLA]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::{AttackType, EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::UTILITY_UMBRELLA, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:UTILITY_UMBRELLA/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.add(EffectEnum::IMMUNITY_WEATHER);
                status::trigger_rune_protect(sim, pokemon, 60000.0, Some(pokemon)); // triggerSafeguard
            })
        })),
        EffectDecl::Instance(sim.singleton("item:UTILITY_UMBRELLA/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.delete(EffectEnum::IMMUNITY_WEATHER);
                sim[pokemon].status.rune_protect_cooldown = 0.0; // safeguardCooldown
            })
        })),
        EffectDecl::Instance(sim.singleton("item:UTILITY_UMBRELLA/2", || {
            OnDamageReceivedEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                if let Some(attacker) = args.attacker {
                    if sim.chance(0.05, Some(pokemon)) {
                        attacker.handle_special_damage(sim, 100.0, AttackType::SPECIAL, Some(pokemon), false, true);
                    }
                }
            })
        })),
    ]
}
