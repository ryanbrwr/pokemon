//! port of core/effects/items.ts:ItemEffects[Item.REAPER_CLOTH]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::REAPER_CLOTH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:REAPER_CLOTH/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.add(EffectEnum::ABILITY_CRIT);
                if crate::abilities::strategy(sim[pokemon].skill).can_crit_by_default() {
                    pokemon.add_crit_power(sim, 50.0, pokemon, 0.0, false);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("item:REAPER_CLOTH/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].effects.delete(EffectEnum::ABILITY_CRIT);
                if crate::abilities::strategy(sim[pokemon].skill).can_crit_by_default() {
                    pokemon.add_crit_power(sim, -50.0, pokemon, 0.0, false);
                }
            })
        })),
    ]
}
