//! `PAC_ROUTE=1`: a scripted archetype route for the hero seat, played by the craft policy.
//!
//! The craft policy keeps its economy, rolling and item crafting; the route decides what comp it plays. From
//! `PAC_ROUTE_FROM` (default 8) the seat commits to the elite archetype (`full-match/benchmark/elite-archetypes.json`)
//! it is most likely to finish, judged by the core it owns and sees in its shop and by each missing family's odds
//! at level 8. It commits by stage 12 at the latest and may pivot once, until `PAC_ROUTE_PIVOT_BY` (default 18),
//! to an archetype it now reaches clearly better. Once committed:
//! - it buys every core unit the shop offers with gold above `PAC_ROUTE_RESERVE`, and core units count as buy
//!   targets in the craft market and are never sold off the bench (`PAC_ROUTE_FORCE`, `PAC_ROUTE_BUY`,
//!   `PAC_ROUTE_KEEP`; `PAC_ROUTE_OFF` discounts new off-archetype families);
//! - it fields core units of at least `PAC_ROUTE_MIN_STAR` stars over unequipped off-archetype units within
//!   `PAC_ROUTE_MARGIN` power, values fielded core in team scoring (`PAC_ROUTE_FIELD`) and lineup swaps never bench
//!   core for off-archetype units;
//! - it gives finished items to core units that fit the archetype's item plan (`PAC_ROUTE_ITEM`);
//! - it levels to 7 from `PAC_ROUTE_L7` and to 8 from `PAC_ROUTE_L8`, and may roll `PAC_ROUTE_ROLLS` extra times.
use super::archetype_commit::{ARCHETYPES, core_weight};
use super::scoring::{active, benchable, family, power};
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
use std::sync::{LazyLock, OnceLock};

pub fn route_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_ROUTE").as_deref() == Ok("1"))
}

fn knob(name: &str, default: f64) -> f64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

struct Knobs {
    from: f64,
    pivot_by: f64,
    buy: f64,
    field: f64,
    off: f64,
    reserve: f64,
    rolls: f64,
    commit: f64,
    pivot: f64,
    level7: f64,
    level8: f64,
    margin: f64,
    force: f64,
    keep: f64,
    item: f64,
    min_star: f64,
}

static K: LazyLock<Knobs> = LazyLock::new(|| Knobs {
    from: knob("PAC_ROUTE_FROM", 8.),
    pivot_by: knob("PAC_ROUTE_PIVOT_BY", 18.),
    buy: knob("PAC_ROUTE_BUY", 12.),
    field: knob("PAC_ROUTE_FIELD", 8.),
    off: knob("PAC_ROUTE_OFF", 4.),
    reserve: knob("PAC_ROUTE_RESERVE", 10.),
    rolls: knob("PAC_ROUTE_ROLLS", 0.),
    commit: knob("PAC_ROUTE_COMMIT", 0.6),
    pivot: knob("PAC_ROUTE_PIVOT", 0.15),
    level7: knob("PAC_ROUTE_L7", 14.),
    level8: knob("PAC_ROUTE_L8", 17.),
    margin: knob("PAC_ROUTE_MARGIN", 15.),
    force: knob("PAC_ROUTE_FORCE", 1.),
    keep: knob("PAC_ROUTE_KEEP", 1.),
    item: knob("PAC_ROUTE_ITEM", 10.),
    min_star: knob("PAC_ROUTE_MIN_STAR", 2.),
});

/// Chance a craft seat that reaches level 8 lands a unit of this family: shop rarities by their level-8 odds,
/// additional picks and regionals sometimes, unique and legendary rarely, special and hatch never.
static ODDS: LazyLock<Vec<Vec<f64>>> = LazyLock::new(|| {
    ARCHETYPES
        .iter()
        .map(|a| {
            a.units
                .iter()
                .map(|u| {
                    let Some(n) = Pkm::parse(&u.family) else { return 0. };
                    let g = &crate::game::data::game_data().pokemons[n.as_str()];
                    if g.additional {
                        return 0.3;
                    }
                    if g.regional {
                        return 0.2;
                    }
                    match crate::data::get_pokemon_data(n).rarity {
                        Rarity::COMMON | Rarity::UNCOMMON | Rarity::RARE => 1.,
                        Rarity::EPIC => 0.6,
                        Rarity::ULTRA => 0.15,
                        Rarity::UNIQUE | Rarity::LEGENDARY => 0.1,
                        _ => 0.,
                    }
                })
                .collect()
        })
        .collect()
});

/// Expected final coverage of an archetype from here: core weight the seat owns (more for evolved copies) and
/// sees in its shop, plus what it can still land at its odds, over the core's total weight.
fn reach(g: &Game, s: Seat, arch: usize) -> f64 {
    let a = &ARCHETYPES[arch];
    let total: f64 = a.units.iter().map(|u| u.freq).sum();
    let mut have = 0.;
    for (k, u) in a.units.iter().enumerate() {
        let stars = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .filter(|id| pokemon::does_count_for_team_size(g, *id) && family(g.world[*id].name).as_str() == u.family)
            .map(|id| g.world[id].stars)
            .fold(0., f64::max);
        let seen = g.state.players[s].shop.iter().any(|n| *n != Pkm::DEFAULT && family(*n).as_str() == u.family);
        have += u.freq
            * if stars > 0. {
                1. + 0.15 * (stars - 1.)
            } else if seen {
                0.6f64.max(0.5 * ODDS[arch][k])
            } else {
                0.5 * ODDS[arch][k]
            };
    }
    have / total.max(1e-9)
}

/// Commits or pivots the route at the start of a preparation.
pub(super) fn update(g: &mut Game, s: Seat) {
    if !g.state.players[s].route {
        return;
    }
    let stage = g.state.stage_level;
    if stage < K.from {
        return;
    }
    let (best, fit) = (0..ARCHETYPES.len())
        .map(|i| (i, reach(g, s, i)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    let (cur, pivoted) = (g.state.players[s].archetype, g.state.players[s].route_pivoted);
    match cur {
        None if fit >= K.commit || stage >= 12. => g.state.players[s].archetype = Some(best),
        Some(cur) if !pivoted && stage <= K.pivot_by && best != cur && fit >= reach(g, s, cur) + K.pivot => {
            g.state.players[s].archetype = Some(best);
            g.state.players[s].route_pivoted = true;
        }
        _ => {}
    }
}

fn committed(g: &Game, s: Seat) -> Option<usize> {
    let gp = &g.state.players[s];
    if gp.route { gp.archetype } else { None }
}

/// Core weight of `n`'s family in the committed archetype.
pub(super) fn core(g: &Game, s: Seat, n: Pkm) -> Option<f64> {
    core_weight(&ARCHETYPES[committed(g, s)?], family(n))
}

/// Desirability shift for a unit: core units by their weight, a penalty for new off-archetype families.
pub(super) fn desirability(g: &Game, s: Seat, n: Pkm, owned_family: bool, upgrade: bool) -> f64 {
    let Some(arch) = committed(g, s) else { return 0. };
    match core_weight(&ARCHETYPES[arch], family(n)) {
        Some(w) => K.buy * (0.5 + w),
        None if !owned_family && !upgrade => -K.off,
        None => 0.,
    }
}

/// Whether the bench must keep this unit (a core unit while committed).
pub(super) fn keep(g: &Game, s: Seat, n: Pkm) -> bool {
    K.keep > 0. && core(g, s, n).is_some()
}

/// Gold the seat keeps when buying a core unit: the lower of the craft hold and the route reserve.
pub(super) fn hold(g: &Game, s: Seat, n: Pkm, hold: f64) -> f64 {
    if core(g, s, n).is_some() { hold.min(K.reserve) } else { hold }
}

/// Level the committed route wants by now: 7 from `PAC_ROUTE_L7`, 8 from `PAC_ROUTE_L8`.
pub(super) fn level(g: &Game, s: Seat) -> f64 {
    let stage = g.state.stage_level;
    match committed(g, s) {
        Some(_) if stage >= K.level8 => 8.,
        Some(_) if stage >= K.level7 => 7.,
        _ => 0.,
    }
}

/// Extra rolls per preparation while committed.
pub(super) fn rolls(g: &Game, s: Seat) -> f64 {
    if committed(g, s).is_some() { K.rolls } else { 0. }
}

/// Team value for the archetype core it fields, counting each family once.
pub(super) fn team(g: &Game, team: &[Pid]) -> f64 {
    let Some(&first) = team.first() else { return 0. };
    let Some(s) = (0..g.state.players.len()).find(|&s| {
        g.state.players[s].route && g.state.players[s].archetype.is_some() && g.world.players[s].board.has(first)
    }) else {
        return 0.;
    };
    let a = &ARCHETYPES[g.state.players[s].archetype.unwrap()];
    let mut seen = vec![];
    let mut v = 0.;
    for &id in team {
        let f = family(g.world[id].name);
        if seen.contains(&f) {
            continue;
        }
        seen.push(f);
        if let Some(w) = core_weight(a, f) {
            v += K.field * (0.5 + w);
        }
    }
    v
}

/// Buys every core unit the shop offers with gold above the route reserve, selling an unequipped off-archetype
/// bench unit when the bench is full.
pub(super) fn buy(g: &mut Game, s: Seat) {
    let Some(arch) = committed(g, s) else { return };
    if K.force == 0. {
        return;
    }
    let rule = g.state.special_game_rule;
    for idx in 0..g.state.players[s].shop.len() {
        let n = g.state.players[s].shop[idx];
        if n == Pkm::DEFAULT || core_weight(&ARCHETYPES[arch], family(n)).is_none() {
            continue;
        }
        if g.world.players[s].money < shop::get_buy_price(g, n, rule) + K.reserve {
            continue;
        }
        if utils::free_space_on_bench(g, s) == 0.0 {
            let off: Option<Pid> = g.world.players[s].board.keys().into_iter().find(|id| {
                let u = &g.world[*id];
                u.position_y == 0
                    && pokemon::can_be_placed(g, *id)
                    && core_weight(&ARCHETYPES[arch], family(u.name)).is_none()
                    && u.items.is_empty()
                    && super::prep::can_sell(g, *id)
            });
            let Some(off) = off else { continue };
            let pokemon_id = g.world[off].id.clone();
            dispatch(g, Command::SellPokemon { player: s, pokemon_id });
        }
        dispatch(g, Command::BuyPokemon { player: s, index: idx });
    }
}

/// Fields core bench units in place of the weakest unequipped off-archetype fielded units, one family at a time,
/// when the core unit is within `PAC_ROUTE_MARGIN` power of the unit it replaces.
pub fn field(g: &mut Game, s: Seat, pol: &Policy) {
    let Some(arch) = committed(g, s) else { return };
    let in_arch = |g: &Game, id: Pid| core_weight(&ARCHETYPES[arch], family(g.world[id].name)).is_some();
    for _ in 0..8 {
        let fielded: Vec<Pkm> = active(g, s).into_iter().map(|id| family(g.world[id].name)).collect();
        let enter = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .filter(|id| {
                g.world[*id].position_y == 0
                    && pokemon::can_be_placed(g, *id)
                    && in_arch(g, *id)
                    && (g.world[*id].stars >= K.min_star || g.state.stage_level >= 20.)
                    && !fielded.contains(&family(g.world[*id].name))
            })
            .max_by(|a, b| power(g, *a, pol).total_cmp(&power(g, *b, pol)));
        let Some(enter) = enter else { return };
        let leave = active(g, s)
            .into_iter()
            .filter(|id| !in_arch(g, *id) && benchable(g, *id) && g.world[*id].items.is_empty())
            .min_by(|a, b| power(g, *a, pol).total_cmp(&power(g, *b, pol)));
        let Some(leave) = leave else { return };
        if power(g, enter, pol) + K.margin < power(g, leave, pol) {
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

/// Item-holder bonus: core units by how well the item fits the archetype's item plan for their family.
pub(super) fn holder(g: &Game, s: Seat, n: Pkm, item: Item) -> f64 {
    let Some(arch) = committed(g, s) else { return 0. };
    super::archetype_commit::item_fit(arch, n, item).map_or(0., |fit| K.item * (0.5 + fit))
}

/// Whether a lineup swap would bench a core unit for an off-archetype one.
pub(super) fn blocks_swap(g: &Game, s: Seat, enter: Pkm, leave: Pkm) -> bool {
    core(g, s, leave).is_some() && core(g, s, enter).is_none()
}
