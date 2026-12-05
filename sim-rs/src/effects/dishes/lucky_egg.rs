//! port of core/effects/dishes.ts:DishEffects[Item.LUCKY_EGG]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::LUCKY_EGG, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:LUCKY_EGG/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            entity.add_luck(sim, 30.0, entity, 0.0, false, false);
            entity.add_ability_power(sim, 30.0, entity, 0.0, false, false);
        })
    }))]
}
