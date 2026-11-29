//! port of core/effects/dishes.ts:DishEffects[Item.MOOMOO_MILK]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnDishConsumedEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::MOOMOO_MILK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:MOOMOO_MILK/0", || {
        OnDishConsumedEffect::new(None, |sim, args| {
            if let Some(entity) = args.entity {
                entity.add_max_hp(sim, 15.0, entity, 0.0, false, true);
            }
        })
    }))]
}
