//! port of core/effects/items.ts:ItemEffects[Item.AIR_BALLOON]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::AIR_BALLOON, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:AIR_BALLOON/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                pokemon.add_dodge_chance(sim, 0.1, pokemon, 0.0, false);
                sim[pokemon].effects.add(EffectEnum::IMMUNITY_BOARD_EFFECTS);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:AIR_BALLOON/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                pokemon.add_dodge_chance(sim, -0.1, pokemon, 0.0, false);
                if !sim[pokemon].items.has(Item::HEAVY_DUTY_BOOTS) {
                    sim[pokemon].effects.delete(EffectEnum::IMMUNITY_BOARD_EFFECTS);
                }
            })
        })),
    ]
}
