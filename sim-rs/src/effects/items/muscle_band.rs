//! port of core/effects/items.ts:ItemEffects[Item.MUSCLE_BAND]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnItemLostInCombatEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::MUSCLE_BAND, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:MUSCLE_BAND/0", || {
            OnDamageReceivedEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].count.muscle_band_count < 20.0 && args.damage > 0.0 {
                    sim[pokemon].count.muscle_band_count += 1.0;
                    if sim[pokemon].count.muscle_band_count % 2.0 == 0.0 {
                        pokemon.add_attack(sim, 1.0, pokemon, 0.0, false, false);
                        pokemon.add_defense(sim, 2.0, pokemon, 0.0, false, false);
                        pokemon.add_speed(sim, 5.0, pokemon, 0.0, false, false);
                    }
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("item:MUSCLE_BAND/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                let stacks = js::floor(sim[pokemon].count.muscle_band_count / 2.0);
                pokemon.add_attack(sim, -stacks, pokemon, 0.0, false, false);
                pokemon.add_defense(sim, -2.0 * stacks, pokemon, 0.0, false, false);
                pokemon.add_speed(sim, -5.0 * stacks, pokemon, 0.0, false, false);
                sim[pokemon].count.muscle_band_count = 0.0;
            })
        })),
    ]
}
