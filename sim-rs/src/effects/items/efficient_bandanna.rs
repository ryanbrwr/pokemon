//! port of core/effects/items.ts:ItemEffects[Item.EFFICIENT_BANDANNA]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::EFFICIENT_BANDANNA, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:EFFICIENT_BANDANNA/0", || {
        OnSimulationStartEffect::new(Some(Origin::Item(Item::EFFICIENT_BANDANNA)), |sim, args| {
            let entity = args.entity;
            for offset in [-1, 0, 1] {
                let ally = sim.board.get_entity_on_cell(sim[entity].position_x + offset, sim[entity].position_y);
                if let Some(ally) = ally {
                    sim[ally].max_pp = js::round(0.85 * sim[ally].max_pp);
                }
            }
        })
    }))]
}
