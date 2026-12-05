//! port of core/effects/items.ts:ItemEffects[Item.RUSTED_SWORD]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::core::pokemon_entity::Eid;
use crate::effects::{EffectDecl, OnDeathEffect, OnItemGainedEffect, OnItemLostInCombatEffect};
use crate::enums::Item;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::RUSTED_SWORD, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:RUSTED_SWORD/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                let v = sim[pokemon].base_atk * 0.5;
                pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:RUSTED_SWORD/1", || {
            OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| {
                let v = -sim[pokemon].base_atk * 0.5;
                pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:RUSTED_SWORD/2", || {
            OnDeathEffect::new(None, |sim, args| {
                let pokemon = args.pokemon;
                sim[pokemon].items.delete(Item::RUSTED_SWORD);
                let team = sim[pokemon].team;
                let mut allies_sort_by_lowest_atk: Vec<Eid> =
                    sim.board.cells.iter().flatten().copied().filter(|p| sim[*p].team == team && *p != pokemon && sim[*p].items.size() < 3).collect();
                allies_sort_by_lowest_atk.sort_by(|a, b| (sim[*a].atk - sim[*b].atk).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
                if let Some(&sword_receiver) = allies_sort_by_lowest_atk.first() {
                    sword_receiver.add_item(sim, Item::RUSTED_SWORD, false);
                }
            })
        })),
    ]
}
