//! port of core/effects/dishes.ts:DishEffects[Item.SWEET_APPLE]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnHitEffect};
use crate::enums::Item;


pub fn register(r: &mut DishRegistry) {
    r.add(Item::SWEET_APPLE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:SWEET_APPLE/0", || {
        OnHitEffect::new(None, |sim, args| {
            let (attacker, target) = (args.attacker, args.target);
            target.add_special_defense(sim, -2.0, attacker, 0.0, false, false);
        })
    }))]
}
