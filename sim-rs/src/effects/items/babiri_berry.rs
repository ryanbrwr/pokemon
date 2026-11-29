//! port of core/effects/items.ts:ItemEffects[Item.BABIRI_BERRY]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackReceivedEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::BABIRI_BERRY, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:BABIRI_BERRY/0", || {
        OnAttackReceivedEffect::new(None, |sim, args| {
            if args.crit {
                args.pokemon.eat_berry(sim, Item::BABIRI_BERRY, None, false, 0.0, false);
            }
        })
    }))]
}
