//! port of core/effects/items.ts:ItemEffects[Item.ABSORB_BULB]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnDamageReceivedEffect};
use crate::enums::{AttackType, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::ABSORB_BULB, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:ABSORB_BULB/0", || {
        OnDamageReceivedEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].hp < 0.5 * sim[pokemon].max_hp {
                let damage = sim[pokemon].physical_damage_reduced + sim[pokemon].special_damage_reduced;
                let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), false, false);
                        }
                    }
                }
                pokemon.remove_item(sim, Item::ABSORB_BULB, false);
            }
        })
    }))]
}
