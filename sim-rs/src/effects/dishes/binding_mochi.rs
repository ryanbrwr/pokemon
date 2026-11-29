//! port of core/effects/dishes.ts:DishEffects[Item.BINDING_MOCHI]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnHitEffect, OnSpawnEffect};
use crate::enums::{EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::BINDING_MOCHI, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("dish:BINDING_MOCHI/0", || {
            OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
                sim[entity].effects.add(EffectEnum::BINDING_MOCHI);
            })
        })),
        EffectDecl::Instance(sim.singleton("dish:BINDING_MOCHI/1", || {
            OnHitEffect::new(None, |sim, args| {
                let (attacker, target) = (args.attacker, args.target);
                if sim[attacker].effects.has(EffectEnum::BINDING_MOCHI) {
                    status::trigger_possessed(sim, target, 5000.0, attacker);
                    sim[attacker].effects.delete(EffectEnum::BINDING_MOCHI);
                }
            })
        })),
    ]
}
