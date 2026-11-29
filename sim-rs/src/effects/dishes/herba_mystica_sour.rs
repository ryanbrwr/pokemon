//! port of core/effects/dishes.ts:DishEffects[Item.HERBA_MYSTICA_SOUR]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::HERBA_MYSTICA_SOUR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:HERBA_MYSTICA_SOUR/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            status::add_electric_field(sim, entity);
        })
    }))]
}
