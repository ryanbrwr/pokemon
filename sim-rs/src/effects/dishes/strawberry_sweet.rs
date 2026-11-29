//! port of core/effects/dishes.ts:DishEffects[Item.STRAWBERRY_SWEET]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnDishConsumedEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::STRAWBERRY_SWEET, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:STRAWBERRY_SWEET/0", || {
        OnDishConsumedEffect::new(None, |sim, args| {
            if let Some(entity) = args.entity {
                entity.add_attack(sim, 3.0, entity, 0.0, false, true);
            }
        })
    }))]
}
