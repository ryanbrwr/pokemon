//! port of core/effects/dishes.ts:DishEffects[Item.SMOKED_FILET]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnDishConsumedEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::SMOKED_FILET, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:SMOKED_FILET/0", || {
        OnDishConsumedEffect::new(None, |sim, args| {
            if let Some(entity) = args.entity {
                entity.add_max_hp(sim, -5.0, entity, 0.0, false, true);
                entity.add_attack(sim, 3.0, entity, 0.0, false, true);
                entity.add_ability_power(sim, 10.0, entity, 0.0, false, true);
            }
        })
    }))]
}
