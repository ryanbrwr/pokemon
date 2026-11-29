//! port of core/effects/dishes.ts:DishEffects[Item.LEEK]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::{EffectEnum, Item};

pub fn register(r: &mut DishRegistry) {
    r.add(Item::LEEK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:LEEK/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            sim[entity].effects.add(EffectEnum::ABILITY_CRIT);
            entity.add_crit_chance(sim, 50.0, entity, 0.0, false);
            if crate::abilities::strategy(sim[entity].skill).can_crit_by_default() {
                entity.add_crit_power(sim, 50.0, entity, 0.0, false);
            }
        })
    }))]
}
