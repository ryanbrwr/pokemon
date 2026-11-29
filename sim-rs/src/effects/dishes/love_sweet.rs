//! port of core/effects/dishes.ts:DishEffects[Item.LOVE_SWEET]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnDishConsumedEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::LOVE_SWEET, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:LOVE_SWEET/0", || {
        OnDishConsumedEffect::new(None, |sim, args| {
            if let Some(entity) = args.entity {
                entity.add_defense(sim, 3.0, entity, 0.0, false, true);
            }
        })
    }))]
}
