//! port of core/effects/dishes.ts:DishEffects[Item.WHIPPED_DREAM]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnHitEffect, OnSpawnEffect};
use crate::enums::{EffectEnum, Item};
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::WHIPPED_DREAM, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("dish:WHIPPED_DREAM/0", || {
            OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
                sim[entity].effects.add(EffectEnum::WHIPPED_DREAM);
            })
        })),
        EffectDecl::Instance(sim.singleton("dish:WHIPPED_DREAM/1", || {
            OnHitEffect::new(None, |sim, args| {
                let (attacker, target) = (args.attacker, args.target);
                if sim[attacker].effects.has(EffectEnum::WHIPPED_DREAM) || sim.chance(0.3, Some(attacker)) {
                    status::trigger_charm(sim, target, 2000.0, Some(attacker), false);
                    sim[attacker].effects.delete(EffectEnum::WHIPPED_DREAM);
                }
            })
        })),
    ]
}
