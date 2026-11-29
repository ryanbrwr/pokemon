//! port of core/effects/dishes.ts:DishEffects[Item.TINY_MUSHROOM]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::TINY_MUSHROOM, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:TINY_MUSHROOM/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            let v = -0.3 * sim[entity].base_hp;
            entity.add_max_hp(sim, v, entity, 0.0, false, false);
            entity.add_speed(sim, 30.0, entity, 0.0, false, false);
        })
    }))]
}
