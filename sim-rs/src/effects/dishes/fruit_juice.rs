//! port of core/effects/dishes.ts:DishEffects[Item.FRUIT_JUICE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::FRUIT_JUICE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:FRUIT_JUICE/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_speed(sim, 50.0, entity, 0.0, false, false);
        })
    }))]
}
