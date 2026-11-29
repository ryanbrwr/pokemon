//! port of core/effects/dishes.ts:DishEffects[Item.LARGE_LEEK]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut DishRegistry) {
    r.add(Item::LARGE_LEEK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:LARGE_LEEK/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            sim[entity].effects.add(EffectEnum::ABILITY_CRIT);
            entity.add_crit_power(sim, 100.0, entity, 0.0, false);
            if crate::abilities::strategy(sim[entity].skill).can_crit_by_default() {
                entity.add_crit_power(sim, 50.0, entity, 0.0, false);
            }
        })
    }))]
}
