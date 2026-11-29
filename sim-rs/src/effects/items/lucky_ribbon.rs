//! port of core/effects/items.ts:ItemEffects[Item.LUCKY_RIBBON]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::LUCKY_RIBBON, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:LUCKY_RIBBON/0", || {
        OnSimulationStartEffect::new(None, |sim, args| {
            let entity = args.entity;
            entity.add_dodge_chance(sim, 0.15, entity, 0.0, false);
        })
    }))]
}
