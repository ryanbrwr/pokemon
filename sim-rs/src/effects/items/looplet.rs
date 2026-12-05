//! port of core/effects/items.ts:ItemEffects[Item.LOOPLET]
//! (+ module constants redBuffOnHitEffect, goldBuffOnKillEffect, greenBuffHealEffect, blueBuffOnAttackEffect)
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{Effect, EffectDecl, OnAttackEffect, OnDamageDealtEffect, OnHitEffect, OnItemGainedEffect, OnItemLostInCombatEffect, OnKillEffect};
use crate::enums::{EffectEnum, Item};
use crate::js;
use crate::models::player::add_money;
use crate::models::status;
use std::rc::Rc;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::LOOPLET, decls);
}

// port of items.ts:redBuffOnHitEffect
fn red_buff_on_hit_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("items:redBuffOnHitEffect", || {
        OnHitEffect::new(None, |sim, args| {
            status::trigger_burn(sim, args.target, 3000.0, Some(args.attacker));
        })
    })
}

// port of items.ts:goldBuffOnKillEffect
fn gold_buff_on_kill_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("items:goldBuffOnKillEffect", || {
        OnKillEffect::new(None, |sim, args| {
            let attacker = args.attacker;
            if let Some(player) = attacker.player(sim) {
                add_money(sim, player, 1.0, true, Some(attacker));
                sim[attacker].count.money_count += 1.0;
            }
        })
    })
}

// port of items.ts:greenBuffHealEffect
fn green_buff_heal_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("items:greenBuffHealEffect", || {
        OnDamageDealtEffect::new(None, |sim, args| {
            if args.target == args.pokemon {
                return; // prevent healing from self-inflicted damage (e.g. Flame Orb)
            }
            let pokemon = args.pokemon;
            pokemon.handle_heal(sim, js::ceil(0.2 * args.damage), pokemon, 0.0, false);
        })
    })
}

// port of items.ts:blueBuffOnAttackEffect
fn blue_buff_on_attack_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("items:blueBuffOnAttackEffect", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            pokemon.add_pp(sim, 5.0, pokemon, 0.0, false);
        })
    })
}

/// `pokemon.player.atlasManager.unlockedNodes.has(node)`
fn has_node(sim: &Simulation, player: usize, node: &str) -> bool {
    sim.players[player].atlas_unlocked_nodes.iter().any(|n| n == node)
}

fn buffs(sim: &Simulation, player: usize) -> [bool; 5] {
    [
        has_node(sim, player, "looplet_pink_buff"),
        has_node(sim, player, "looplet_red_buff"),
        has_node(sim, player, "looplet_gold_buff"),
        has_node(sim, player, "looplet_green_buff"),
        has_node(sim, player, "looplet_blue_buff"),
    ]
}

fn on_gained(sim: &mut Simulation, pokemon: Eid) {
    let Some(player) = pokemon.player(sim) else { return };
    let [pink_buff, red_buff, gold_buff, green_buff, blue_buff] = buffs(sim, player);
    if pink_buff {
        pokemon.add_luck(sim, 20.0, pokemon, 0.0, false, false);
        sim[pokemon].effects.add(EffectEnum::IMMUNITY_CRIT_ATTACKS);
    }
    if red_buff {
        let v = js::round(sim[pokemon].base_atk * 0.2);
        pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
        let e = red_buff_on_hit_effect(sim);
        sim[pokemon].effects_set.add(e);
    }
    if gold_buff {
        pokemon.add_speed(sim, 20.0, pokemon, 0.0, false, false);
        let e = gold_buff_on_kill_effect(sim);
        sim[pokemon].effects_set.add(e);
    }
    if green_buff {
        let v = js::round(0.2 * sim[pokemon].base_hp);
        pokemon.add_max_hp(sim, v, pokemon, 0.0, false, false);
        let e = green_buff_heal_effect(sim);
        sim[pokemon].effects_set.add(e);
    }
    if blue_buff {
        pokemon.add_pp(sim, 20.0, pokemon, 0.0, false);
        let e = blue_buff_on_attack_effect(sim);
        sim[pokemon].effects_set.add(e);
    }
    if pink_buff && red_buff && gold_buff && green_buff && blue_buff {
        status::trigger_rune_protect(sim, pokemon, 5000.0, Some(pokemon)); // triggerSafeguard
    }
}

fn on_lost(sim: &mut Simulation, pokemon: Eid) {
    let Some(player) = pokemon.player(sim) else { return };
    let [pink_buff, red_buff, gold_buff, green_buff, blue_buff] = buffs(sim, player);
    if pink_buff {
        pokemon.add_luck(sim, -20.0, pokemon, 0.0, false, false);
        sim[pokemon].effects.delete(EffectEnum::IMMUNITY_CRIT_ATTACKS);
    }
    if red_buff {
        let v = -js::round(sim[pokemon].base_atk * 0.2);
        pokemon.add_attack(sim, v, pokemon, 0.0, false, false);
        let e = red_buff_on_hit_effect(sim);
        sim[pokemon].effects_set.delete(&e);
    }
    if gold_buff {
        pokemon.add_speed(sim, -20.0, pokemon, 0.0, false, false);
        let e = gold_buff_on_kill_effect(sim);
        sim[pokemon].effects_set.delete(&e);
    }
    if green_buff {
        let v = js::round(-0.2 * sim[pokemon].base_hp);
        pokemon.add_max_hp(sim, v, pokemon, 0.0, false, false);
        let e = green_buff_heal_effect(sim);
        sim[pokemon].effects_set.delete(&e);
    }
    if blue_buff {
        pokemon.add_pp(sim, -20.0, pokemon, 0.0, false);
        let e = blue_buff_on_attack_effect(sim);
        sim[pokemon].effects_set.delete(&e);
    }
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:LOOPLET/0", || OnItemGainedEffect::new(None, |sim, pokemon, _item| on_gained(sim, pokemon)))),
        EffectDecl::Instance(sim.singleton("item:LOOPLET/1", || OnItemLostInCombatEffect::new(None, |sim, pokemon, _item| on_lost(sim, pokemon)))),
    ]
}
