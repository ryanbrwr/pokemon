//! port of core/effects/dishes.ts:DishEffects[Item.RAGE_CANDY_BAR]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::RAGE_CANDY_BAR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:RAGE_CANDY_BAR/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_attack(sim, 10.0, entity, 0.0, false, false);
        })
    }))]
}
