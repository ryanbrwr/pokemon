//! port of core/effects/dishes.ts:DishEffects[Item.BERRY_JUICE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut DishRegistry) {
    r.add(Item::BERRY_JUICE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:BERRY_JUICE/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_shield(sim, 100.0, entity, 0.0, false);
            sim[entity].effects.add(EffectEnum::BERRY_JUICE);
        })
    }))]
}
