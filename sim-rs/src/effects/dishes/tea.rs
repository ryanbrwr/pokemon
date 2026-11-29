//! port of core/effects/dishes.ts:DishEffects[Item.TEA]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::TEA, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:TEA/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_pp(sim, 60.0, entity, 0.0, false);
        })
    }))]
}
