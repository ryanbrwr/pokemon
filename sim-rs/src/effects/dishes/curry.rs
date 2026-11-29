//! port of core/effects/dishes.ts:DishEffects[Item.CURRY]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::CURRY, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:CURRY/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            status::trigger_rage(sim, entity, 3000.0);
        })
    }))]
}
