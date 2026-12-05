//! port of core/effects/items.ts:ItemEffects[Item.FLAME_ORB]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::{EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::FLAME_ORB, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:FLAME_ORB/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.add(EffectEnum::IMMUNITY_FREEZE);
                let base_atk = sim[pokemon].base_atk;
                pokemon.add_attack(sim, base_atk, pokemon, 0.0, false, false);
                status::trigger_burn(sim, pokemon, 300000.0, Some(pokemon));
            })
        })),
        EffectDecl::Instance(sim.singleton("item:FLAME_ORB/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.delete(EffectEnum::IMMUNITY_FREEZE);
                let base_atk = sim[pokemon].base_atk;
                pokemon.add_attack(sim, -base_atk, pokemon, 0.0, false, false);
                sim[pokemon].status.burn_cooldown = 0.0;
            })
        })),
    ]
}
