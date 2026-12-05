//! port of core/effects/items.ts:ItemEffects[Item.ENERGY_ROOT]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnShieldGainedEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::ENERGY_ROOT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:ENERGY_ROOT/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                // convert pre-existing shield
                let amount_converted = js::round(sim[pokemon].shield / 2.0);
                sim[pokemon].shield = js::at_least(0.0, sim[pokemon].shield - amount_converted);
                pokemon.add_max_hp(sim, amount_converted, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:ENERGY_ROOT/1", || {
            OnShieldGainedEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                let amount_converted = js::round(args.shield_amount_gained / 2.0);
                sim[pokemon].shield = js::at_least(0.0, sim[pokemon].shield - amount_converted);
                pokemon.add_max_hp(sim, amount_converted, pokemon, 0.0, false, false);
            })
        })),
    ]
}
