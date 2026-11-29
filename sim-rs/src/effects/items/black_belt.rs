//! port of core/effects/items.ts:ItemEffects[Item.BLACK_BELT]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::BLACK_BELT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:BLACK_BELT/0", || {
        OnAttackEffect::new(None, |sim, args| {
            if args.crit {
                let pokemon = args.pokemon;
                pokemon.add_shield(sim, js::ceil(0.33 * args.total_taken_damage), pokemon, 0.0, false);
            }
        })
    }))]
}
