//! port of core/effects/dishes.ts:DishEffects[Item.ROCK_SALT]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::ROCK_SALT, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:ROCK_SALT/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            status::trigger_rune_protect(sim, entity, 10000.0, Some(entity));
            let v = 0.15 * sim[entity].max_hp;
            entity.add_shield(sim, v, entity, 0.0, false);
        })
    }))]
}
