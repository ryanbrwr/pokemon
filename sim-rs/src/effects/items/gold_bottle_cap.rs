//! port of core/effects/items.ts:ItemEffects[Item.GOLD_BOTTLE_CAP]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnItemGainedEffect, OnItemRemovedEffect, OnKillEffect};
use crate::enums::Item;
use crate::models::player::add_money;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::GOLD_BOTTLE_CAP, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:GOLD_BOTTLE_CAP/0", || {
            OnItemGainedEffect::new(None, |sim, pokemon, _item| {
                let money = pokemon.player(sim).map(|p| sim.players[p].money).unwrap_or(0.0);
                pokemon.add_crit_power(sim, money, pokemon, 0.0, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:GOLD_BOTTLE_CAP/1", || {
            OnItemRemovedEffect::new(None, |sim, pokemon, _item| {
                let money = pokemon.player(sim).map(|p| sim.players[p].money).unwrap_or(0.0);
                pokemon.add_crit_power(sim, -money, pokemon, 0.0, false);
            })
        })),
        EffectDecl::Instance(sim.singleton("item:GOLD_BOTTLE_CAP/2", || {
            OnKillEffect::new(None, |sim, args| {
                let (attacker, target) = (args.attacker, args.target);
                if let Some(player) = attacker.player(sim) {
                    let team = sim[attacker].team;
                    let is_last_enemy = sim[target].team != team
                        && !sim.board.cells.iter().flatten().any(|p| sim[*p].team != team && (sim[*p].hp > 0.0 || sim[*p].status.resurrecting));
                    sim[attacker].count.bottle_cap_count += 1.0;
                    let money_gained = if is_last_enemy { sim[attacker].count.bottle_cap_count + 1.0 } else { 1.0 };
                    add_money(sim, player, money_gained, true, Some(attacker));
                    sim[attacker].count.money_count += money_gained;
                    if is_last_enemy && sim[attacker].count.bottle_cap_count >= 10.0 {
                        crate::effects::passives::add_title(sim, player, "LUCKY");
                    }
                }
            })
        })),
    ]
}
