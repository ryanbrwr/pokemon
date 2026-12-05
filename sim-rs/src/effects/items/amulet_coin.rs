//! port of core/effects/items.ts:ItemEffects[Item.AMULET_COIN]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnKillEffect};
use crate::enums::Item;
use crate::models::player::add_money;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::AMULET_COIN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:AMULET_COIN/0", || {
        OnKillEffect::new(None, |sim, args| {
            let attacker = args.attacker;
            if let Some(player) = attacker.player(sim) {
                add_money(sim, player, 1.0, true, Some(attacker));
                sim[attacker].count.money_count += 1.0;
                sim[attacker].count.amulet_coin_count += 1.0;
                if sim[attacker].count.amulet_coin_count >= 5.0 {
                    crate::effects::passives::add_title(sim, player, "LUCKY");
                }
            }
        })
    }))]
}
