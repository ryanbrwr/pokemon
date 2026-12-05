//! port of core/effects/dishes.ts:DishEffects[Item.CASTELIACONE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnHitEffect, OnSpawnEffect};
use crate::enums::{EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::CASTELIACONE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("dish:CASTELIACONE/0", || {
            OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
                sim[entity].effects.add(EffectEnum::CASTELIACONE);
            })
        })),
        EffectDecl::Instance(sim.singleton("dish:CASTELIACONE/1", || {
            OnHitEffect::new(None, |sim, args| {
                let (attacker, target) = (args.attacker, args.target);
                if sim[attacker].effects.has(EffectEnum::CASTELIACONE) || sim.chance(0.3, Some(attacker)) {
                    status::trigger_freeze(sim, target, 2000.0, Some(attacker));
                    sim[attacker].effects.delete(EffectEnum::CASTELIACONE);
                }
            })
        })),
    ]
}
