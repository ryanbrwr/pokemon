//! port of core/effects/dishes.ts:DishEffects[Item.HERBA_MYSTICA_BITTER]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::HERBA_MYSTICA_BITTER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:HERBA_MYSTICA_BITTER/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            status::add_grass_field(sim, entity);
        })
    }))]
}
