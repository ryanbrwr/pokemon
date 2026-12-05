//! port of core/effects/items.ts:ItemEffects[Item.STAR_PIECE]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::STAR_PIECE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:STAR_PIECE/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].stars = js::at_most(5.0, sim[pokemon].stars + 1.0);
                if sim[pokemon].stars == 5.0 {
                    if let Some(player) = pokemon.player(sim) {
                        crate::effects::passives::add_title(sim, player, "FIVE_STARS");
                    }
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("item:STAR_PIECE/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                sim[pokemon].stars = js::at_least(1.0, sim[pokemon].stars - 1.0);
            })
        })),
    ]
}
