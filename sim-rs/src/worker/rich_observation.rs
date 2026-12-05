//! The version-6 observation: everything a player can see, with every unit, item and trait
//! described by fixed tables built once from the engine's own data and our measured values.
//! Layout and network side: `training::rich`.
use crate::{
    data,
    enums::*,
    game::{Game, Seat, enums::GamePhaseState, pokemon, utils},
    models::pokemon::Pid,
    training::rich::{GLOBAL, GROUP_LIMITS, GROUPS, TRAITS, UNIT},
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

const STATIC: usize = 30 + TRAITS;
const T: usize = 23 + TRAITS;
const DYNAMIC: usize = 30;
const _: () = assert!(STATIC + DYNAMIC == UNIT);

fn bounded(v: f64) -> f64 {
    if v.is_finite() { v.clamp(-1., 1.) } else { 0. }
}
fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}
static UNIT_VALUE: LazyLock<Value> = LazyLock::new(|| {
    json(include_str!("../../../full-match/benchmark/unit-effects-3.json"))["value"].take()
});
static ITEM_VALUE: LazyLock<Value> = LazyLock::new(|| {
    json(include_str!("../../../full-match/benchmark/item-effects-2.json"))["base"].take()
});

/// The 6.11.2 component slots: the 8 basic components, FOSSIL_STONE, SILK_SCARF. v7 splits the
/// fossil into nine fossil stones; all of them (and the generic FOSSIL_STONE) share the fossil slot.
fn component_slot(item: Item) -> Option<usize> {
    if item == Item::FOSSIL_STONE || FOSSIL_STONES.contains(&item) {
        return Some(8);
    }
    if item == Item::SILK_SCARF {
        return Some(9);
    }
    ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF.iter().position(|c| *c == item).filter(|&i| i < 8)
}
/// Measured unit value; a unit measured before it existed (v7 Megas, Terapagos Terastal...) takes
/// the value of the form it evolves from, the nearest measured one up the chain.
fn unit_value(name: Pkm) -> f64 {
    static PREVIOUS: LazyLock<HashMap<Pkm, Pkm>> = LazyLock::new(|| {
        let mut m = HashMap::new();
        for (&n, u) in &data::data().units {
            for &e in std::iter::once(&u.evolution).chain(u.evolutions.iter()) {
                if e != Pkm::DEFAULT && e != n {
                    m.entry(e).or_insert(n);
                }
            }
        }
        m
    });
    let mut cur = name;
    for _ in 0..8 {
        if let Some(v) = UNIT_VALUE[cur.as_str()].as_f64() {
            return v;
        }
        match PREVIOUS.get(&cur) {
            Some(&p) => cur = p,
            None => break,
        }
    }
    0.
}
/// Static unit descriptor (30 + TRAITS): base stats (10), rarity (9), stars and evolution (4),
/// types (TRAITS), ability flags (3), power score, measured value, additional and regional (4).
static UNITS: LazyLock<HashMap<Pkm, [f64; STATIC]>> = LazyLock::new(|| {
    let d = data::data();
    let game = crate::game::data::game_data();
    d.units
        .iter()
        .map(|(&name, u)| {
            let mut f = [0.; STATIC];
            let base = [
                u.hp / 300.,
                u.atk / 30.,
                u.def / 15.,
                u.spe_def / 15.,
                u.speed / 100.,
                u.range / 4.,
                u.max_pp / 150.,
                u.ap / 100.,
                u.crit_chance / 50.,
                u.crit_power / 3.,
            ];
            f[..10].copy_from_slice(&base);
            if let Some(r) = Rarity::ALL.iter().position(|&r| r == u.rarity) {
                f[10 + r] = 1.;
            }
            let next = d.units.get(&u.evolution).filter(|_| u.evolution != Pkm::DEFAULT);
            f[19] = u.stars / 3.;
            f[20] = f64::from(next.is_some() || !u.evolutions.is_empty());
            if let Some(n) = next {
                f[21] = if u.hp > 0. { n.hp / u.hp - 1. } else { 0. };
                f[22] = if u.atk > 0. { n.atk / u.atk - 1. } else { 0. };
            }
            for t in &u.types {
                f[23 + *t as usize] = 1.;
            }
            if let Some(a) = d.abilities.get(&u.skill) {
                f[T] = f64::from(a.requires_target);
                f[T + 1] = f64::from(a.can_crit_by_default);
            }
            f[T + 2] = f64::from(u.passive != Passive::NONE);
            f[T + 3] = game.pokemons.get(name.as_str()).map_or(0., |p| p.power_score / 10.);
            f[T + 4] = unit_value(name) / 0.2;
            f[T + 5] = f64::from(u.additional);
            f[T + 6] = f64::from(u.regional);
            (name, f.map(bounded))
        })
        .collect()
});
static FAMILY: LazyLock<HashMap<Pkm, Pkm>> = LazyLock::new(|| {
    let game = crate::game::data::game_data();
    data::data()
        .units
        .keys()
        .map(|&name| {
            let family = game
                .pokemons
                .get(name.as_str())
                .and_then(|d| d.family.as_deref())
                .and_then(Pkm::parse)
                .unwrap_or(name);
            (name, family)
        })
        .collect()
});
fn family(name: Pkm) -> Pkm {
    FAMILY.get(&name).copied().unwrap_or(name)
}

/// Item descriptor: granted stats (8), measured value, component, grants a synergy.
#[derive(Clone, Copy, Default)]
struct ItemInfo {
    stats: [f64; 8],
    value: f64,
    component: bool,
    _synergy: bool,
}
static ITEMS: LazyLock<HashMap<Item, ItemInfo>> = LazyLock::new(|| {
    Item::ALL
        .iter()
        .map(|&item| {
            let mut stats = [0.; 8];
            for &(stat, v) in data::item_stats(item) {
                let (i, scale) = match stat {
                    Stat::HP => (0, 100.),
                    Stat::ATK => (1, 10.),
                    Stat::DEF => (2, 10.),
                    Stat::SPE_DEF => (3, 10.),
                    Stat::AP => (4, 50.),
                    Stat::PP => (5, 30.),
                    Stat::SPEED => (6, 30.),
                    Stat::CRIT_CHANCE => (7, 30.),
                    _ => continue,
                };
                stats[i] = bounded(v / scale);
            }
            let info = ItemInfo {
                stats,
                value: bounded(ITEM_VALUE[item.as_str()].as_f64().unwrap_or(0.) / 0.06),
                component: ITEM_COMPONENTS.contains(&item),
                _synergy: synergy_given_by_item(item).is_some(),
            };
            (item, info)
        })
        .collect()
});
static RECIPES: LazyLock<Vec<(Item, Item)>> = LazyLock::new(|| {
    crate::game::data::game_data()
        .config("ItemRecipe")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(_, parts)| {
            Some((Item::parse(parts[0].as_str()?)?, Item::parse(parts[1].as_str()?)?))
        })
        .collect()
});
/// Per-tier numeric buff of each trait (the first `<TRAIT>_*_PER_SYNERGY_TIER` constant), scaled to its largest value.
static BUFFS: LazyLock<Vec<Vec<f64>>> = LazyLock::new(|| {
    let config = &crate::game::data::game_data().config;
    let mut keys: Vec<_> = config.keys().filter(|k| k.ends_with("_PER_SYNERGY_TIER")).collect();
    keys.sort();
    Synergy::ALL
        .iter()
        .map(|t| {
            keys.iter()
                .find(|k| k.starts_with(&format!("{}_", t.as_str())))
                .and_then(|k| config[*k].as_array())
                .map(|values| {
                    let values: Vec<f64> = values.iter().filter_map(Value::as_f64).collect();
                    let peak = values.iter().fold(0., |m: f64, v| m.max(v.abs()));
                    values.iter().map(|v| if peak > 0. { v / peak } else { 0. }).collect()
                })
                .unwrap_or_default()
        })
        .collect()
});
static PVE: LazyLock<Vec<u32>> = LazyLock::new(|| {
    crate::game::data::game_data()
        .pve_stages
        .as_object()
        .map(|m| m.keys().filter_map(|k| k.parse().ok()).collect())
        .unwrap_or_default()
});

fn field_and_bench(g: &Game, seat: Seat) -> (Vec<Pid>, Vec<Pid>) {
    let mut field = Vec::new();
    let mut bench = Vec::new();
    for id in g.world.players[seat].board.keys() {
        let unit = &g.world[id];
        if pokemon::does_count_for_team_size(g, id) {
            if unit.position_y > 0 {
                field.push(id)
            } else if unit.position_y == 0 && pokemon::can_be_placed(g, id) {
                bench.push(id)
            }
        }
    }
    (field, bench)
}
fn tier(t: Synergy, n: f64) -> (usize, usize, Option<f64>) {
    let steps = data::synergy_thresholds(t);
    let active = steps.iter().filter(|&&s| s <= n).count();
    (active, steps.len(), steps.iter().copied().find(|&s| s > n))
}
/// Consecutive wins and losses at the end of a player's round history.
fn streaks(g: &Game, seat: Seat) -> (f64, f64) {
    let h = &g.world.players[seat].history;
    let last = h.last().map(|r| r.result.clone());
    let run = h.iter().rev().take_while(|r| Some(&r.result) == last.as_ref()).count() as f64;
    match last.as_deref() {
        Some("WIN") => (run, 0.),
        Some("DEFEAT") => (0., run),
        _ => (0., 0.),
    }
}
fn item_sums(items: impl Iterator<Item = Item>, out: &mut [f64; 12]) {
    // count, components, completed, stats (8), value; synergy items are counted by the caller.
    for item in items {
        let info = ITEMS.get(&item).copied().unwrap_or_default();
        out[0] += 1.;
        out[1 + usize::from(!info.component)] += 1.;
        for i in 0..8 {
            out[3 + i] += info.stats[i];
        }
        out[11] += info.value;
    }
}

struct Context {
    /// Unit names the observing player owns, with copies.
    owned: HashMap<Pkm, usize>,
    families: Vec<Pkm>,
    counts: [f64; TRAITS],
}
fn unit_row(
    out: &mut Vec<f64>,
    name: Pkm,
    role: usize,
    instance: Option<&crate::models::pokemon::Pokemon>,
    c: &Context,
    opponent: bool,
) {
    let start = out.len();
    match UNITS.get(&name) {
        Some(f) => out.extend_from_slice(f),
        None => out.extend([0.; STATIC]),
    }
    let base = data::data().units.get(&name);
    let mut d = [0.; DYNAMIC];
    d[0] = 1.;
    d[1 + role] = 1.;
    let (hp, atk, ap, range, pp, stars) = match (instance, base) {
        (Some(u), _) => (u.max_hp, u.atk, u.ap, u.range, u.max_pp, u.stars),
        (None, Some(u)) => (u.max_hp, u.atk, u.ap, u.range, u.max_pp, u.stars),
        _ => (0., 0., 0., 0., 0., 1.),
    };
    d[5..11].copy_from_slice(&[hp / 300., atk / 30., ap / 100., range / 4., pp / 150., stars / 3.]);
    if let Some(u) = instance {
        d[11] = u.position_x as f64 / 8.;
        d[12] = u.position_y as f64 / 4.;
        let mut sums = [0.; 12];
        item_sums(u.items.values().into_iter(), &mut sums);
        d[13] = sums[0] / 3.;
        d[14] = sums[1] / 3.;
        d[15] = sums[2] / 3.;
        for i in 0..8 {
            d[16 + i] = sums[3 + i] / 3.;
        }
        d[24] = sums[11] / 3.;
        d[25] = u
            .items
            .values()
            .into_iter()
            .filter(|i| synergy_given_by_item(*i).is_some())
            .count() as f64
            / 2.;
    }
    let copies = c.owned.get(&name).copied().unwrap_or(0) as f64;
    d[26] = copies / 3.;
    d[27] = f64::from(copies >= 2.);
    d[28] = f64::from(
        role == 2
            && copies == 0.
            && base.is_some_and(|u| {
                u.types.iter().any(|&t| {
                    let n = c.counts[t as usize];
                    tier(t, n).2.is_some_and(|s| s - n == 1.)
                })
            }),
    );
    d[29] = f64::from(opponent && c.families.contains(&family(name)));
    out.extend(d.map(bounded));
    debug_assert_eq!(out.len() - start, UNIT);
}

/// See `training::rich` for the layout. Global block (354): economy and tempo (18), last five
/// rounds (10), held items (22), own traits (31 x 6), next opponent traits (31 x 2), opponents (7 x 8).
pub fn rich_observation(g: &Game, seat: Seat) -> Vec<f64> {
    let p = &g.world.players[seat];
    let ps = &g.state.players[seat];
    let rule = g.state.special_game_rule;
    let (field, bench) = field_and_bench(g, seat);
    let mut owned = HashMap::new();
    for id in p.board.keys() {
        *owned.entry(g.world[id].name).or_insert(0usize) += 1;
    }
    let mut counts = [0.; TRAITS];
    for (t, n) in p.synergies.entries() {
        counts[t as usize] = n;
    }
    let c = Context {
        families: owned.keys().map(|&n| family(n)).collect(),
        owned,
        counts,
    };
    let mut out = Vec::with_capacity(GLOBAL + GROUPS + 60 * UNIT);
    // Economy and tempo (18).
    let money = p.money.max(0.);
    let band = (money / 10.).floor().min(p.max_interest.max(0.));
    let threshold = data::data().config["experience"]["ExpTable"][crate::js::json_number(p.level)]
        .as_f64()
        .unwrap_or(p.experience);
    let alive: Vec<_> = (0..g.seats()).filter(|&s| g.state.players[s].alive).collect();
    let max_team = utils::max_team_size(p.level, rule);
    let (wins, losses) = streaks(g, seat);
    let stage = g.state.stage_level;
    out.extend([
        band / 5.,
        (money % 10.) / 10.,
        money / 100.,
        f64::from(money >= 10. * p.max_interest.max(1.)),
        (threshold - p.experience) / 32.,
        if threshold > 0. { p.experience / threshold } else { 1. },
        f64::from(p.level >= 9.),
        (max_team - field.len() as f64) / 9.,
        max_team / 10.,
        alive.iter().filter(|&&s| s != seat && g.world.players[s].life > p.life).count() as f64 / 7.,
        wins / 5.,
        losses / 5.,
        stage / 40.,
        f64::from(PVE.contains(&(stage as u32))),
        f64::from(g.state.phase == GamePhaseState::TOWN),
        f64::from(g.state.phase == GamePhaseState::FIGHT),
        p.shop_free_rolls / 3.,
        f64::from(ps.shop_locked),
    ]);
    // Last five rounds (10).
    for i in 0..5 {
        match p.history.iter().rev().nth(i) {
            Some(r) => out.extend([
                1.,
                match r.result.as_str() {
                    "WIN" => 1.,
                    "DEFEAT" => -1.,
                    _ => 0.,
                },
            ]),
            None => out.extend([0., 0.]),
        }
    }
    // Held items (22): components, completed count, granted stats, measured value, makeable recipes, synergy items.
    let mut components = [0.; 10];
    for item in &p.items {
        if let Some(i) = component_slot(*item) {
            components[i] += 1.;
        }
    }
    let mut sums = [0.; 12];
    item_sums(p.items.iter().copied(), &mut sums);
    let makeable = RECIPES
        .iter()
        .filter(|(a, b)| {
            let have = |x: &Item| p.items.iter().filter(|i| *i == x).count();
            if a == b { have(a) >= 2 } else { have(a) >= 1 && have(b) >= 1 }
        })
        .count() as f64;
    out.extend(components.map(|v| v / 3.));
    out.push(sums[2] / 5.);
    out.extend((0..8).map(|i| sums[3 + i] / 3.));
    out.push(sums[11] / 3.);
    out.push(makeable / 5.);
    out.push(p.items.iter().filter(|i| synergy_given_by_item(**i).is_some()).count() as f64 / 3.);
    // Own traits (186).
    for t in Synergy::ALL {
        let n = c.counts[t as usize];
        let (active, steps, next) = tier(t, n);
        let buffs = &BUFFS[t as usize];
        out.extend([
            n / 8.,
            if steps == 0 { 0. } else { active as f64 / steps as f64 },
            next.map_or(0., |s| (s - n) / 4.),
            f64::from(active > 0),
            buffs.get(active).copied().unwrap_or(0.),
            buffs.get(active + 1).copied().unwrap_or(0.),
        ]);
    }
    // Opponents by health; the next opponent's traits (62), then each opponent (56).
    let mut rivals: Vec<Seat> = alive.iter().copied().filter(|&s| s != seat).collect();
    rivals.sort_by(|&a, &b| {
        g.world.players[b].life.total_cmp(&g.world.players[a].life).then(a.cmp(&b))
    });
    let next = rivals.iter().copied().find(|&r| g.world.players[r].id == ps.opponent_id);
    for t in Synergy::ALL {
        match next {
            Some(r) => {
                let n = g.world.players[r].synergies.get(t).unwrap_or(0.);
                let (active, steps, _) = tier(t, n);
                out.extend([n / 8., if steps == 0 { 0. } else { active as f64 / steps as f64 }]);
            }
            None => out.extend([0., 0.]),
        }
    }
    let boards: Vec<Vec<Pid>> = rivals.iter().map(|&r| field_and_bench(g, r).0).collect();
    for i in 0..7 {
        let Some(&r) = rivals.get(i) else {
            out.extend([0.; 8]);
            continue;
        };
        let q = &g.world.players[r];
        let tiers: usize = q.synergies.entries().into_iter().map(|(t, n)| tier(t, n).0).sum();
        let competing = q
            .board
            .keys()
            .into_iter()
            .filter(|&id| c.families.contains(&family(g.world[id].name)))
            .count() as f64;
        out.extend([
            1.,
            q.life / 100.,
            q.level / 9.,
            q.money.max(0.) / 100.,
            streaks(g, r).0 / 5.,
            f64::from(Some(r) == next),
            tiers as f64 / 12.,
            competing / 5.,
        ]);
    }
    debug_assert_eq!(out.len(), GLOBAL);
    for v in out.iter_mut() {
        *v = bounded(*v);
    }
    // Unit groups.
    let shop: Vec<Pkm> = ps.shop.iter().copied().filter(|&n| n != Pkm::DEFAULT).collect();
    let sizes = [
        field.len(),
        bench.len(),
        shop.len(),
    ]
    .into_iter()
    .chain((0..7).map(|i| boards.get(i).map_or(0, Vec::len)))
    .zip(GROUP_LIMITS)
    .map(|(n, limit)| n.min(limit));
    let sizes: Vec<usize> = sizes.collect();
    out.extend(sizes.iter().map(|&n| n as f64));
    for (role, ids) in [(0, &field), (1, &bench)] {
        for &id in ids.iter().take(sizes[role]) {
            let u = &g.world[id];
            unit_row(&mut out, u.name, role, Some(u), &c, false);
        }
    }
    for &name in shop.iter().take(sizes[2]) {
        unit_row(&mut out, name, 2, None, &c, false);
    }
    for (i, ids) in boards.iter().enumerate().take(7) {
        for &id in ids.iter().take(sizes[3 + i]) {
            let u = &g.world[id];
            unit_row(&mut out, u.name, 3, Some(u), &c, true);
        }
    }
    out
}

/// Fixed knowledge tables are built on first use; call at startup to keep that cost out of play.
pub fn warm() {
    LazyLock::force(&UNITS);
    LazyLock::force(&ITEMS);
    LazyLock::force(&FAMILY);
    LazyLock::force(&RECIPES);
    LazyLock::force(&BUFFS);
    LazyLock::force(&PVE);
}
