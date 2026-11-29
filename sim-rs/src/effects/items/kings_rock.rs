//! port of core/effects/items.ts:ItemEffects[Item.KINGS_ROCK]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::KINGS_ROCK, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:KINGS_ROCK/0", || {
        OnSimulationStartEffect::new(None, |sim, args| {
            let entity = args.entity;
            let v = 0.2 * sim[entity].max_hp;
            entity.add_shield(sim, v, entity, 0.0, false);
        })
    }))]
}
