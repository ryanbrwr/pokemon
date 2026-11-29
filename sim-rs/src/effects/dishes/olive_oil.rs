//! port of core/effects/dishes.ts:DishEffects[Item.OLIVE_OIL]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::OLIVE_OIL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:OLIVE_OIL/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_dodge_chance(sim, 0.2, entity, 0.0, false);
        })
    }))]
}
