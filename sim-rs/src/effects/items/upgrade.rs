//! port of core/effects/items.ts:ItemEffects[Item.UPGRADE]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect, OnItemLostInCombatEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::UPGRADE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:UPGRADE/0", || {
            OnAttackEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                pokemon.add_speed(sim, 5.0, pokemon, 0.0, false, false);
                sim[pokemon].count.upgrade_count += 1.0;
            })
        })),
        EffectDecl::Instance(sim.singleton("item:UPGRADE/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                let v = -5.0 * sim[pokemon].count.upgrade_count;
                pokemon.add_speed(sim, v, pokemon, 0.0, false, false);
                sim[pokemon].count.upgrade_count = 0.0;
            })
        })),
    ]
}
