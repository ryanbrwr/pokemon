//! Scripted late-game reachability rule (`PAC_L9ROLL=1`): from `PAC_L9_FROM` (default `PAC_L9_STAGE - 3`) it buys
//! XP toward level 9 keeping `PAC_L9_RESERVE` gold (default 10) banked, and from `PAC_L9_STAGE` (default 24) or level 9
//! it spends everything on XP and rolls, buying ULTRA copies and copies of owned 3-stage lines below 3★, then
//! fields bench units worth more gold than the cheapest unequipped fielded unit.
use super::scoring::{active, benchable, family};
use crate::{
    enums::{Pkm, Rarity},
    game::{Game, Seat, commands::{Command, dispatch}, models::experience, pokemon, shop, utils},
    worker::resources::unit_value,
};
use std::collections::HashSet;

struct Cfg {
    from: f64,
    target: f64,
    reserve: f64,
}

fn cfg() -> Option<&'static Cfg> {
    static C: std::sync::OnceLock<Option<Cfg>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        (std::env::var("PAC_L9ROLL").as_deref() == Ok("1")).then(|| {
            let f = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
            let target = f("PAC_L9_STAGE", 24.0);
            Cfg { from: f("PAC_L9_FROM", target - 3.0), target, reserve: f("PAC_L9_RESERVE", 10.0) }
        })
    })
    .as_ref()
}

pub fn enabled() -> bool {
    cfg().is_some()
}

/// Whether the network's rolls and XP buys are withheld so gold banks toward level 9.
pub fn saving(g: &Game, s: Seat) -> bool {
    cfg().is_some_and(|c| g.state.stage_level >= c.from && g.world.players[s].level < 9.0)
}

fn max_stars(p: Pkm) -> f64 {
    let units = &crate::data::data().units;
    let (mut cur, mut best) = (p, units.get(&p).map_or(1.0, |u| u.stars));
    for _ in 0..4 {
        match units.get(&cur).map(|u| u.evolution) {
            Some(e) if e != Pkm::DEFAULT && e != cur => {
                cur = e;
                best = best.max(units.get(&e).map_or(1.0, |u| u.stars));
            }
            _ => break,
        }
    }
    best
}

fn is_ultra(p: Pkm) -> bool {
    crate::data::data().units.get(&p).is_some_and(|u| u.rarity == Rarity::ULTRA)
}

/// Families worth buying: ULTRA lines and 3-stage lines with an owned unit that can still evolve.
fn wanted(g: &Game, s: Seat) -> HashSet<Pkm> {
    g.world.players[s]
        .board
        .keys()
        .into_iter()
        .map(|id| &g.world[id])
        .filter(|u| u.evolution != Pkm::DEFAULT && u.evolution_rule == "count")
        .filter(|u| is_ultra(u.name) || max_stars(u.name) >= 3.0)
        .map(|u| family(u.name))
        .collect()
}

fn make_room(g: &mut Game, s: Seat, keep: &HashSet<Pkm>) -> bool {
    if utils::free_space_on_bench(g, s) > 0.0 {
        return true;
    }
    let mut cands: Vec<_> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|id| {
            let u = &g.world[*id];
            u.position_y == 0 && u.items.is_empty() && !keep.contains(&family(u.name))
        })
        .collect();
    cands.sort_by(|a, b| unit_value(g.world[*a].name).total_cmp(&unit_value(g.world[*b].name)));
    let off = cands.into_iter().find(|id| super::prep::can_sell(g, *id));
    let Some(off) = off else { return false };
    let pokemon_id = g.world[off].id.clone();
    dispatch(g, Command::SellPokemon { player: s, pokemon_id });
    utils::free_space_on_bench(g, s) > 0.0
}

/// Runs the level/roll rule for one planning phase; returns whether it bought or levelled.
pub fn apply(g: &mut Game, s: Seat) -> bool {
    let Some(c) = cfg() else { return false };
    let stage = g.state.stage_level;
    if stage < c.from || !g.state.players[s].alive {
        return false;
    }
    let rule = g.state.special_game_rule;
    let all_in = stage >= c.target;
    let reserve = if all_in { 0.0 } else { c.reserve };
    let mut acted = false;
    for _ in 0..40 {
        let p = &g.world.players[s];
        if p.level >= 9.0 || p.money < experience::get_level_up_cost(rule) + reserve || !experience::can_level_up(g, s) {
            break;
        }
        dispatch(g, Command::LevelUp { player: s });
        acted = true;
    }
    if !(all_in || g.world.players[s].level >= 9.0) {
        return buy_pass(g, s, c.reserve) || acted;
    }
    for _ in 0..60 {
        acted |= buy_pass(g, s, reserve);
        let p = &g.world.players[s];
        if p.shop_free_rolls <= 0.0 && p.money < 2.0 + reserve {
            break;
        }
        dispatch(g, Command::ShopReroll { player: s });
    }
    acted
}

/// Swaps the most valuable placeable bench unit in for the cheapest unequipped fielded unit while it gains gold value.
pub fn field(g: &mut Game, s: Seat) {
    if !enabled() || g.state.stage_level < cfg().map_or(99.0, |c| c.from) {
        return;
    }
    for _ in 0..9 {
        let enter = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .filter(|id| g.world[*id].position_y == 0 && pokemon::can_be_placed(g, *id) && pokemon::does_count_for_team_size(g, *id))
            .max_by(|a, b| unit_value(g.world[*a].name).total_cmp(&unit_value(g.world[*b].name)));
        let Some(enter) = enter else { return };
        let cap = super::scoring::cap(g, s);
        let fielded = active(g, s);
        if fielded.len() < cap {
            let Some((x, y)) = free_cell(g, s) else { return };
            let id = g.world[enter].id.clone();
            dispatch(g, Command::DragDropPokemon { player: s, id, x, y });
            if g.world[enter].position_y == 0 {
                return;
            }
            continue;
        }
        let leave = fielded
            .into_iter()
            .filter(|id| benchable(g, *id) && g.world[*id].items.is_empty())
            .min_by(|a, b| unit_value(g.world[*a].name).total_cmp(&unit_value(g.world[*b].name)));
        let Some(leave) = leave else { return };
        if unit_value(g.world[enter].name) < unit_value(g.world[leave].name) + 3.0 {
            return;
        }
        let (x, y) = (g.world[leave].position_x, g.world[leave].position_y);
        let id = g.world[enter].id.clone();
        dispatch(g, Command::DragDropPokemon { player: s, id, x, y });
        if g.world[enter].position_y == 0 {
            return;
        }
    }
}

fn free_cell(g: &Game, s: Seat) -> Option<(i32, i32)> {
    let taken: HashSet<(i32, i32)> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .map(|id| (g.world[id].position_x, g.world[id].position_y))
        .collect();
    (1..=3).rev().flat_map(|y| (0..8).map(move |x| (x, y))).find(|c| !taken.contains(c))
}

/// Buys every shop slot that is an ULTRA (up to 3 families) or a copy of a wanted family, keeping `reserve` gold.
fn buy_pass(g: &mut Game, s: Seat, reserve: f64) -> bool {
    let rule = g.state.special_game_rule;
    let mut acted = false;
    let mut want = wanted(g, s);
    let ultra_families: HashSet<Pkm> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .map(|id| g.world[id].name)
        .filter(|n| is_ultra(*n))
        .map(family)
        .collect();
    for idx in 0..g.state.players[s].shop.len() {
        let n = g.state.players[s].shop[idx];
        if n == Pkm::DEFAULT {
            continue;
        }
        let f = family(n);
        let new_ultra = is_ultra(n) && ultra_families.len() < 3 && !ultra_families.contains(&f);
        if !(want.contains(&f) || new_ultra) {
            continue;
        }
        if g.world.players[s].money < shop::get_buy_price(g, n, rule) + reserve {
            continue;
        }
        want.insert(f);
        if !make_room(g, s, &want) {
            continue;
        }
        dispatch(g, Command::BuyPokemon { player: s, index: idx });
        acted = true;
    }
    acted
}
