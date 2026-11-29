//! port of core/effects/items.ts:ItemEffects[Item.SMOKE_BALL]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::core::pokemon_entity::Eid;
use crate::effects::{EffectDecl, OnDamageReceivedEffect, OnDeathEffect};
use crate::enums::Item;
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::SMOKE_BALL, decls);
}

// port of items.ts:smokeBallEffect
fn smoke_ball_effect(sim: &mut Simulation, pokemon: Eid) {
    let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
    for cell in cells {
        if let Some(v) = cell.value {
            if sim[v].team != sim[pokemon].team {
                status::trigger_paralysis(sim, v, 4000.0, Some(pokemon), false);
                status::trigger_blinded(sim, v, 4000.0, Some(pokemon), false);
            }
        }
    }
    pokemon.remove_item(sim, Item::SMOKE_BALL, false);
    if sim[pokemon].hp > 0.0 {
        pokemon.add_shield(sim, 50.0, pokemon, 0.0, false);
        pokemon.fly_away(sim, Some(false), Some(false));
    }
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:SMOKE_BALL/0", || {
            OnDamageReceivedEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].hp > 0.0 && sim[pokemon].hp < 0.4 * sim[pokemon].max_hp {
                    smoke_ball_effect(sim, pokemon);
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("item:SMOKE_BALL/1", || {
            OnDeathEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                if sim[pokemon].items.has(Item::SMOKE_BALL) {
                    smoke_ball_effect(sim, pokemon);
                }
            })
        })),
    ]
}
