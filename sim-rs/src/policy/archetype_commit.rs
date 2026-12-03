//! `PAC_ARCHETYPE=1`: commit the hero seat to one elite archetype and build toward it.
//!
//! Archetypes come from `full-match/benchmark/elite-archetypes.json`: k-medoids clusters of deduped, non-holdout
//! human top-4 boards, each with its core unit families, their usual forms and their cluster-modal items. From
//! `PAC_ARCHETYPE_STAGE` (default 10) the seat commits to the archetype whose core best overlaps the families it
//! owns. After that, each preparation it buys core units from the shop with gold above a reserve, sells
//! off-archetype bench units to make room, swaps core bench units in for off-archetype fielded ones, and the item
//! planner and picker score items by the archetype's item plan.
use super::scoring::{active, family, power};
use super::Policy;
use crate::{
    enums::*,
    game::{
        Game, Seat,
        commands::{Command, dispatch},
        pokemon, shop, utils,
    },
    models::pokemon::Pid,
};
use serde::Deserialize;
use std::sync::{LazyLock, OnceLock};

#[derive(Deserialize)]
pub struct ArchetypeUnit {
    pub family: String,
    pub freq: f64,
    pub items: Vec<String>,
}

#[derive(Deserialize)]
pub struct Archetype {
    pub size: usize,
    pub units: Vec<ArchetypeUnit>,
}

pub static ARCHETYPES: LazyLock<Vec<Archetype>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../full-match/benchmark/elite-archetypes.json")).unwrap()
});

pub fn archetype_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_ARCHETYPE").as_deref() == Ok("1"))
}

fn commit_stage() -> f64 {
    static STAGE: OnceLock<f64> = OnceLock::new();
    *STAGE.get_or_init(|| std::env::var("PAC_ARCHETYPE_STAGE").ok().and_then(|v| v.parse().ok()).unwrap_or(10.0))
}

fn owned_families(g: &Game, s: Seat) -> Vec<Pkm> {
    g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|id| pokemon::does_count_for_team_size(g, *id))
        .map(|id| family(g.world[id].name))
        .collect()
}

pub(super) fn core_weight(a: &Archetype, f: Pkm) -> Option<f64> {
    a.units.iter().find(|u| u.family == f.as_str()).map(|u| u.freq)
}

/// Index of the archetype the seat is committed to, committing first when it is time.
pub fn committed(g: &mut Game, s: Seat) -> Option<usize> {
    let gp = &g.state.players[s];
    if !gp.archetype_commit {
        return None;
    }
    if let Some(a) = gp.archetype {
        return Some(a);
    }
    if g.state.stage_level < commit_stage() {
        return None;
    }
    let owned = owned_families(g, s);
    let best = (0..ARCHETYPES.len()).max_by(|&a, &b| {
        let score = |i: usize| {
            let arch = &ARCHETYPES[i];
            let overlap: f64 = owned.iter().filter_map(|f| core_weight(arch, *f)).sum();
            overlap + (arch.size as f64).ln() * 0.05
        };
        score(a).total_cmp(&score(b))
    })?;
    g.state.players[s].archetype = Some(best);
    Some(best)
}

/// Archetype item-plan fit for `item` on `unit`: 1.0 for the family's first item down to 0.4 for its fourth,
/// 0 when the item is not in the plan. None when the unit's family is not in the archetype.
pub fn item_fit(arch: usize, unit: Pkm, item: Item) -> Option<f64> {
    let f = family(unit);
    let u = ARCHETYPES[arch].units.iter().find(|u| u.family == f.as_str())?;
    Some(u.items.iter().position(|i| i == item.as_str()).map_or(0.0, |k| 1.0 - 0.2 * k as f64))
}

/// Buys core units from the shop with gold above the reserve (20 before stage 20, then 0), selling off-archetype
/// bench units when the bench is full, then rerolls up to `PAC_ARCHETYPE_ROLLS` times (default 0) to look for more.
pub fn shop_toward(g: &mut Game, s: Seat, arch: usize) {
    static ROLLS: OnceLock<usize> = OnceLock::new();
    let rolls = *ROLLS.get_or_init(|| std::env::var("PAC_ARCHETYPE_ROLLS").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    let reserve = if g.state.stage_level < 20.0 { 20.0 } else { 0.0 };
    buy_core(g, s, arch, reserve);
    for _ in 0..rolls {
        if g.world.players[s].shop_free_rolls <= 0.0 && g.world.players[s].money < 2.0 + reserve {
            break;
        }
        dispatch(g, Command::ShopReroll { player: s });
        buy_core(g, s, arch, reserve);
    }
}

fn buy_core(g: &mut Game, s: Seat, arch: usize, reserve: f64) {
    let rule = g.state.special_game_rule;
    for idx in 0..g.state.players[s].shop.len() {
        let n = g.state.players[s].shop[idx];
        if n == Pkm::DEFAULT || core_weight(&ARCHETYPES[arch], family(n)).is_none() {
            continue;
        }
        if g.world.players[s].money < shop::get_buy_price(g, n, rule) + reserve {
            continue;
        }
        if utils::free_space_on_bench(g, s) == 0.0 {
            let off: Option<Pid> = g.world.players[s].board.keys().into_iter().find(|id| {
                let u = &g.world[*id];
                u.position_y == 0
                    && pokemon::can_be_placed(g, *id)
                    && core_weight(&ARCHETYPES[arch], family(u.name)).is_none()
                    && u.items.is_empty()
            });
            let Some(off) = off else { continue };
            let pokemon_id = g.world[off].id.clone();
            dispatch(g, Command::SellPokemon { player: s, pokemon_id });
        }
        dispatch(g, Command::BuyPokemon { player: s, index: idx });
    }
}

/// Swaps core bench units in for the weakest off-archetype fielded units when they are at least as strong.
pub fn field_toward(g: &mut Game, s: Seat, arch: usize, pol: &Policy) {
    let in_arch = |g: &Game, id: Pid| core_weight(&ARCHETYPES[arch], family(g.world[id].name)).is_some();
    for _ in 0..8 {
        let bench: Vec<Pid> = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .filter(|id| g.world[*id].position_y == 0 && pokemon::can_be_placed(g, *id) && in_arch(g, *id))
            .collect();
        let Some(&enter) = bench.iter().max_by(|a, b| power(g, **a, pol).total_cmp(&power(g, **b, pol))) else {
            return;
        };
        let leave = active(g, s)
            .into_iter()
            .filter(|id| !in_arch(g, *id) && g.world[*id].items.is_empty())
            .min_by(|a, b| power(g, *a, pol).total_cmp(&power(g, *b, pol)));
        let Some(leave) = leave else { return };
        if g.world[enter].stars < g.world[leave].stars {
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

/// How much of the committed archetype's core the seat fields, by frequency weight: 1.0 means every core family
/// is on the field.
pub fn coverage(g: &Game, s: Seat, arch: usize) -> f64 {
    let field: Vec<Pkm> = active(g, s).into_iter().map(|id| family(g.world[id].name)).collect();
    let a = &ARCHETYPES[arch];
    let total: f64 = a.units.iter().map(|u| u.freq).sum();
    let have: f64 = a.units.iter().filter(|u| field.iter().any(|f| f.as_str() == u.family)).map(|u| u.freq).sum();
    have / total.max(1e-9)
}
