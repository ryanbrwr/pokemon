//! port of core/effects/dishes.ts:DishEffects[Item.BALM_MUSHROOM]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect, Origin, PeriodicEffect};
use crate::enums::{EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::BALM_MUSHROOM, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:BALM_MUSHROOM/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            status::trigger_rune_protect(sim, entity, 30000.0, Some(entity));
            entity.add_speed(sim, 30.0, entity, 0.0, false, false);
            sim[entity].effects.add(EffectEnum::BALM_MUSHROOM);
            let e = PeriodicEffect::new(Some(Origin::Item(Item::BALM_MUSHROOM)), 1000.0, |sim, entity, _this| {
                let v = 0.1 * sim[entity].max_hp;
                entity.handle_heal(sim, v, entity, 0.0, false);
            });
            sim[entity].effects_set.add(e);
        })
    }))]
}
