//! port of core/effects/dishes.ts:DishEffects[Item.SIRUPY_APPLE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnHitEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::SIRUPY_APPLE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:SIRUPY_APPLE/0", || {
        OnHitEffect::new(None, |sim, args| {
            let (attacker, target) = (args.attacker, args.target);
            if sim.chance(0.3, Some(attacker)) {
                status::trigger_paralysis(sim, target, 3000.0, Some(attacker), false);
            }
        })
    }))]
}
