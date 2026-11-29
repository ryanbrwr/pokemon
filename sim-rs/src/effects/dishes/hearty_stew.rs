//! port of core/effects/dishes.ts:DishEffects[Item.HEARTY_STEW]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::HEARTY_STEW, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:HEARTY_STEW/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            let v = 0.3 * sim[entity].base_hp;
            entity.add_max_hp(sim, v, entity, 0.0, false, false);
            if sim[entity].items.has(Item::COOKING_POT) {
                status::trigger_burn(sim, entity, 5000.0, Some(entity));
            }
        })
    }))]
}
