//! Game side of models/colyseus-models/pokemon.ts (board model getters/mutators used by commands,
//! per-class hooks), models/pokemon-factory.ts, config/game/pokemons.ts alt forms and the
//! game-time effect entries of core/effects/{items,passives}.ts (OnStageStart, OnItemDropped,
//! OnChangePosition, OnEvolution, OnSpotlightChange, OnGroundDigging, OnItemUnequipped), which the
//! combat registries keep inert.
//! Owners: `hooks.rs` + this file = batch `evolution`; `effects.rs`, `factory.rs`, `regions.rs` = batch `pokemon`.
//! Stat adders (`addAttack`, `addMaxHP`, ...) and `beforeSimulationStart` / `onSpawn` are core
//! (`models::pokemon::Pokemon` methods, `before_simulation_start`, `on_spawn`); `applyStat` is
//! core `models::player::apply_stat_board`.
pub mod effects;
pub mod factory;
pub mod hooks;
pub mod regions;

use crate::enums::*;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

// port of synergies.ts:hasSynergy(pokemon, synergy) (= pokemon.hasSynergy)
pub fn has_synergy(g: &Game, pid: Pid, synergy: Synergy) -> bool {
    let types = &p(g, pid).types;
    types.has(synergy) || types.has(Synergy::STELLAR)
}

fn p(g: &Game, pid: Pid) -> &crate::models::pokemon::Pokemon {
    &g.world.pokemons[pid.0 as usize]
}

// port of evolution-manager.ts:EvolutionManager.isFinal (excluded from shops when obtained)
pub fn is_final(g: &Game, pid: Pid) -> bool {
    let pk = p(g, pid);
    if pk.passive == Passive::CORSOLA || pk.passive == Passive::AVALUGG {
        return false;
    }
    !pk.has_evolution() || pk.evolution_rule != "count"
}

// port of pokemon.ts:Pokemon.canBePlaced
pub fn can_be_placed(g: &Game, pid: Pid) -> bool {
    p(g, pid).name != Pkm::EGG
}

// port of pokemon.ts:Pokemon.canBeCloned
pub fn can_be_cloned(g: &Game, pid: Pid) -> bool {
    let pk = p(g, pid);
    !matches!(
        pk.rarity,
        Rarity::UNIQUE | Rarity::LEGENDARY | Rarity::HATCH
    ) && pk.passive != Passive::INANIMATE
        && !matches!(pk.name, Pkm::DITTO | Pkm::EGG)
}

// port of pokemon.ts:Pokemon.canEat
pub fn can_eat(g: &Game, pid: Pid) -> bool {
    let pk = p(g, pid);
    pk.passive != Passive::INANIMATE
        && !UNOWNS.contains(&pk.name)
        && !TATSUGIRIS.contains(&pk.name)
        && (pk.dishes.size() == 0 || (pk.items.has(Item::BIG_EATER_BELT) && pk.dishes.size() == 1))
}

// port of pokemon.ts:Pokemon.doesCountForTeamSize
pub fn does_count_for_team_size(g: &Game, pid: Pid) -> bool {
    let pk = p(g, pid);
    pk.passive != Passive::INANIMATE && !pk.items.has(Item::GOLD_BOW)
}

// port of pokemon.ts:Pokemon.addItem(item, player) / addItems(items, player)
pub fn add_items(g: &mut Game, pid: Pid, items: &[Item], player: Seat) {
    if !p(g, pid).can_hold_items {
        return;
    }
    for &item in items {
        g.world.pokemons[pid.0 as usize].items.add(item);
    }
    crate::game::models::player::update_synergies(g, player);
}

// port of core/effects/items.ts:unequipItem / unequipItems (v7; was pokemon.ts:removeItems)
// 1) remove items, 2) remove synergies no longer given, 3) OnItemUnequippedEffects per item
pub fn remove_items(g: &mut Game, pid: Pid, items: &[Item], player: Seat) {
    crate::models::player::remove_items(&mut g.world, pid, items);
    let native = crate::data::data().units.get(&p(g, pid).name).map(|u| u.types.clone()).unwrap_or_default();
    for item in items {
        let Some(syn) = synergy_given_by_item(*item) else {
            continue;
        };
        let pk = p(g, pid);
        if pk.items.values().iter().any(|i| synergy_given_by_item(*i) == Some(syn)) {
            continue;
        }
        if syn == Synergy::STELLAR {
            let pk = &mut g.world.pokemons[pid.0 as usize];
            pk.types.delete(syn);
            // give back native types removed by Stellar
            let mut types = crate::js::OrderedSet::new();
            for t in native.iter().copied().chain(pk.types.values()) {
                types.add(t);
            }
            pk.types = types;
        }
        if p(g, pid).passive == Passive::RKS_SYSTEM {
            if let Some(disc) = memory_discs_by_synergy(syn) {
                if !g.world.players[player].items.contains(&disc) {
                    g.world.players[player].items.push(disc);
                }
            }
        }
    }
    for &item in items {
        effects::on_item_unequipped(g, pid, item, player);
    }
}
