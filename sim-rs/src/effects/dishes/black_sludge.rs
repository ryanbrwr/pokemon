//! port of core/effects/dishes.ts:DishEffects[Item.BLACK_SLUDGE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect, Origin, PeriodicEffect};
use crate::enums::{Item, Synergy};
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::BLACK_SLUDGE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:BLACK_SLUDGE/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            if sim[entity].types.has(Synergy::POISON) {
                let e = PeriodicEffect::new(Some(Origin::Item(Item::BLACK_SLUDGE)), 2000.0, |sim, entity, _this| {
                    let v = 0.05 * sim[entity].max_hp;
                    entity.handle_heal(sim, v, entity, 0.0, false);
                });
                sim[entity].effects_set.add(e);
            } else {
                status::trigger_poison(sim, entity, 30000.0, Some(entity));
            }
        })
    }))]
}
