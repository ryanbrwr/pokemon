//! port of core/effects/items.ts:ItemEffects[Item.DEEP_SEA_TOOTH]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::DEEP_SEA_TOOTH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:DEEP_SEA_TOOTH/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            pokemon.add_pp(sim, 5.0, pokemon, 0.0, false);
            if args.has_attack_killed {
                pokemon.add_pp(sim, 15.0, pokemon, 0.0, false);
            }
        })
    }))]
}
