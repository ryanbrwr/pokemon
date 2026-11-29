//! port of core/effects/items.ts:ItemEffects[Item.REPEAT_BALL]
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemRemovedEffect};
use crate::enums::Item;
use crate::js;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::REPEAT_BALL, decls);
}

// port of items.ts:Item.REPEAT_BALL repeatBallValue
fn repeat_ball_value(sim: &Simulation, pokemon: Eid) -> f64 {
    let rerolls = pokemon.player(sim).and_then(|seat| sim.hooks.as_ref().map(|h| h.reroll_count(seat))).unwrap_or(0.0);
    js::floor((rerolls + sim.stage_level) / 2.0)
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:REPEAT_BALL/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                let v = repeat_ball_value(sim, pokemon);
                pokemon.add_shield(sim, v * 2.0, pokemon, 0.0, false);
                pokemon.add_speed(sim, v, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:REPEAT_BALL/1", || {
            OnItemRemovedEffect::new(None, |sim, pokemon, _item| {
                let v = repeat_ball_value(sim, pokemon);
                pokemon.add_shield(sim, -v * 2.0, pokemon, 0.0, false);
                pokemon.add_speed(sim, -v, pokemon, 0.0, false, false);
            })
        })),
    ]
}
