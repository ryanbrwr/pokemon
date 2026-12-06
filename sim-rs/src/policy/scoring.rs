use super::{Plan, Policy};
use crate::{
    data,
    enums::*,
    game::{Game, Seat, pokemon, utils::max_team_size},
    models::pokemon::Pid,
};
use serde_json::Value;
use std::{collections::HashSet, sync::{LazyLock, OnceLock}};

pub fn meta_deploy_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_META_DEPLOY").as_deref() == Ok("1"))
}

static UNIT_VALUES: LazyLock<[Value; 3]> = LazyLock::new(|| {
    [
        include_str!("../../../full-match/benchmark/unit-effects.json"),
        include_str!("../../../full-match/benchmark/unit-effects-2.json"),
        include_str!("../../../full-match/benchmark/unit-effects-3.json"),
    ]
    .map(|s| serde_json::from_str::<Value>(s).unwrap()["value"].take())
});
pub(super) static ITEM_MEASURE: LazyLock<[Value; 2]> = LazyLock::new(|| {
    [
        include_str!("../../../full-match/benchmark/item-effects.json"),
        include_str!("../../../full-match/benchmark/item-effects-2.json"),
    ]
    .map(|s| serde_json::from_str(s).unwrap())
});
pub(super) static RECIPES: LazyLock<Vec<(Item, Item, Item)>> = LazyLock::new(|| {
    crate::game::data::game_data().config["ItemRecipe"]
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(name, parts)| {
            Some((
                Item::parse(name)?,
                Item::parse(parts[0].as_str()?)?,
                Item::parse(parts[1].as_str()?)?,
            ))
        })
        .collect()
});
pub(super) fn stat(item: Item, kind: Stat) -> f64 {
    data::item_stats(item)
        .iter()
        .find(|(s, _)| *s == kind)
        .map_or(0., |(_, v)| *v)
}
pub(super) fn family(name: Pkm) -> Pkm {
    crate::game::data::game_data()
        .pokemons
        .get(name.as_str())
        .and_then(|d| d.family.as_deref())
        .and_then(Pkm::parse)
        .unwrap_or(name)
}
pub(super) fn benchable(g: &Game, id: Pid) -> bool {
    crate::game::data::game_data().pokemons[g.world[id].name.as_str()].can_be_benched
}
pub(super) fn active(g: &Game, seat: Seat) -> Vec<Pid> {
    g.world.players[seat]
        .board
        .keys()
        .into_iter()
        .filter(|id| g.world[*id].position_y > 0 && pokemon::does_count_for_team_size(g, *id))
        .collect()
}
pub(super) fn cap(g: &Game, seat: Seat) -> usize {
    max_team_size(g.world.players[seat].level, g.state.special_game_rule) as usize
}
pub(super) fn item_value(i: Item) -> f64 {
    match i {
        Item::CHOICE_SPECS => 9.,
        Item::MAX_ELIXIR | Item::KINGS_ROCK | Item::WONDER_BOX => 7.,
        Item::SHELL_BELL | Item::SOUL_DEW | Item::ROCKY_HELMET | Item::ASSAULT_VEST => 6.,
        Item::MUSCLE_BAND => 5.,
        Item::WIDE_LENS => 4.,
        Item::MAGNET => 1.,
        _ => {
            2.4 + stat(i, Stat::AP) / 25.
                + stat(i, Stat::HP) / 40.
                + stat(i, Stat::ATK) / 4.
                + stat(i, Stat::PP) / 16.
                + stat(i, Stat::SPEED) / 22.
        }
    }
}
pub(super) fn measured_unit(name: Pkm, pol: &Policy) -> f64 {
    pol.unit_table
        * 50.
        * UNIT_VALUES[pol.unit_round as usize][name.as_str()]
            .as_f64()
            .unwrap_or(0.)
}
pub(super) fn power(g: &Game, id: Pid, pol: &Policy) -> f64 {
    let u = &g.world[id];
    measured_unit(u.name, pol)
        + u.max_hp / 34.
        + u.atk / 3.
        + u.stars * 4.
        + u.speed / 32.
        + (u.def + u.spe_def) / 5.
        + u.items.values().iter().fold(0., |s, i| {
            let base = item_value(*i) * 0.8;
            if meta_deploy_enabled() {
                let bis = crate::worker::human_meta::human_meta_prior()
                    .bis_item_score(u.name.as_str(), i.as_str()) as f64;
                s + base + 2.2 * bis
            } else {
                s + base
            }
        })
        + match u.rarity {
            Rarity::LEGENDARY => 3.,
            Rarity::UNIQUE => 1.5,
            _ => 0.,
        }
}
pub(super) fn score(g: &Game, team: &[Pid], plan: &Plan, pol: &Policy) -> f64 {
    let mut seen = HashSet::new();
    let mut counts: crate::js::OrderedMap<Synergy, f64> = crate::js::OrderedMap::new();
    let mut value = 0.;
    let mut melee = 0;
    for &id in team {
        let u = &g.world[id];
        value += power(g, id, pol);
        melee += usize::from(u.range <= 1.);
        for t in u.types.values() {
            if seen.insert((family(u.name), t)) {
                counts.set(t, counts.get(t).unwrap_or(0.) + 1.);
            }
        }
    }
    for t in counts.keys() {
        let count = counts.get(t).unwrap();
        let limits = data::synergy_thresholds(t);
        let tier = limits.iter().filter(|v| **v <= count).count() as f64;
        let trait_value = if t == Synergy::WATER {
            1.7
        } else {
            pol.trait_value - 0.2
        };
        let depth = if pol.lineup_progression > 0. && tier > 0. {
            0.58 + f64::from(tier >= 2.) * 1.62 + (tier - 2.).max(0.) * 2.2
        } else {
            tier
        };
        // Real late boards run seven or more units of one trait; reward each family past four.
        if pol.trait_depth > 0. && count >= 5. {
            value += pol.trait_depth * 1.5 * (count - 4.);
        }
        value += depth * trait_value
            + count.min(4.)
                * if plan.traits.iter().any(|s| s == t.as_str()) {
                    0.8
                } else {
                    0.22
                };
        value += trait_weight(pol, t) * 2. * count;
        if let Some(f) = &plan.vertical_target {
            // Real late boards field seven to nine units of one trait: commit the board to the target.
            if pol.mono_trait > 0. && f.trait_name == t.as_str() {
                value += pol.mono_trait * 2. * count;
            }
            if f.trait_name == t.as_str() && limits.contains(&f.tier) {
                let realized = limits.iter().filter(|v| **v <= count.min(f.tier)).count() as f64;
                value += trait_value.max(4.)
                    * ((realized - 1.).max(0.) * 0.55
                        + if count >= f.tier {
                            0.22
                        } else if count + 1. == f.tier {
                            0.17
                        } else {
                            0.
                        });
            }
        }
    }
    if meta_deploy_enabled() {
        let meta = crate::worker::human_meta::human_meta_prior();
        for &id in team {
            let u = &g.world[id];
            value += 2.4 * (meta.unit_score(u.name.as_str()) as f64 - 0.35);
        }
        let n = team.len();
        if n >= 2 {
            let mut pair_sum = 0.0f64;
            for i in 0..n {
                let na = g.world[team[i]].name.as_str();
                for j in (i + 1)..n {
                    let nb = g.world[team[j]].name.as_str();
                    pair_sum += meta.pair_synergy(na, nb) as f64;
                }
            }
            value += 1.6 * (pair_sum / (n as f64).max(1.0));
        }
        for t in counts.keys() {
            let count = counts.get(t).unwrap();
            let limits = data::synergy_thresholds(t);
            let tier = limits.iter().filter(|v| **v <= count).count() as f64;
            if tier >= 3.0 {
                value += 4.5 * (tier - 2.0);
            }
        }
    }
    if team.len() >= 3 && (melee == 0 || melee == team.len()) {
        value -= 3.5;
    }
    value + super::roles::role_score(g, team, &counts, pol) + super::route::team(g, team)
}
pub(super) fn select_team(
    g: &Game,
    owned: &[Pid],
    slots: usize,
    plan: &Plan,
    pol: &Policy,
    look: bool,
) -> Vec<Pid> {
    let pinned: Vec<_> = owned
        .iter()
        .copied()
        .filter(|id| {
            pol.legal_formation > 0.
                && g.world[*id].position_y > 0
                && !benchable(g, *id)
                && pokemon::does_count_for_team_size(g, *id)
        })
        .take(slots)
        .collect();
    let mut pool: Vec<_> = owned
        .iter()
        .copied()
        .filter(|id| {
            pokemon::can_be_placed(g, *id)
                && pokemon::does_count_for_team_size(g, *id)
                && !pinned.contains(id)
        })
        .collect();
    pool.sort_by(|a, b| power(g, *b, pol).total_cmp(&power(g, *a, pol)));
    pool.truncate(15usize.saturating_sub(pinned.len()));
    let pool = [pinned.as_slice(), &pool].concat();
    let mut team = pinned.clone();
    while team.len() < slots && team.len() < pool.len() {
        let mut best = None;
        let mut max = f64::NEG_INFINITY;
        for id in &pool {
            if team.contains(id) {
                continue;
            }
            team.push(*id);
            let value = score(g, &team, plan, pol);
            team.pop();
            if value > max {
                best = Some(*id);
                max = value;
            }
        }
        team.push(best.unwrap());
    }
    for _ in 0..2 {
        let mut gain = score(g, &team, plan, pol);
        let mut best = None;
        for &id in &pool {
            if team.contains(&id) {
                continue;
            }
            for i in 0..team.len() {
                if pinned.contains(&team[i]) {
                    continue;
                }
                let mut alt = team.clone();
                alt[i] = id;
                let s = score(g, &alt, plan, pol);
                if s > gain {
                    best = Some(alt);
                    gain = s
                }
            }
        }
        match best {
            Some(alt) => team = alt,
            None => break,
        }
    }
    if look && team.len() >= 5 && pool.len() - team.len() >= 2 {
        let mut mids = vec![];
        let bench: Vec<_> = pool
            .iter()
            .copied()
            .filter(|id| !team.contains(id))
            .collect();
        for &id in &bench {
            for i in 0..team.len() {
                if !benchable(g, team[i]) {
                    continue;
                }
                let mut alt = team.clone();
                alt[i] = id;
                let s = score(g, &alt, plan, pol);
                mids.push((s, id, alt));
            }
        }
        mids.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut gain = score(g, &team, plan, pol);
        for (_, first, mid) in mids.into_iter().take(4) {
            for &id in &bench {
                if id == first {
                    continue;
                }
                for i in 0..mid.len() {
                    if mid[i] == first || !benchable(g, mid[i]) {
                        continue;
                    }
                    let mut alt = mid.clone();
                    alt[i] = id;
                    let s = score(g, &alt, plan, pol);
                    if s > gain {
                        team = alt;
                        gain = s;
                    }
                }
            }
        }
    }
    team
}
pub(super) fn equip(g: &mut Game, seat: Seat, i: Item, id: Pid) {
    let p = &g.world[id];
    crate::game::commands::dispatch(g,crate::game::commands::Command::DragDropItem{player:seat,item:i,zone:"board".into(),index:p.position_x+8*p.position_y});
}
pub(super) fn move_unit(g: &mut Game, seat: Seat, id: Pid, x: i32, y: i32) {
    let uid = g.world[id].id.clone();
    crate::game::commands::dispatch(g,crate::game::commands::Command::DragDropPokemon{player:seat,id:uid,x,y})
}
pub fn deploy_lineup(g: &mut Game, seat: Seat, team: &[Pid], columns: &[i32], ranged_row: i32) {
    let squares = |row: i32| {
        let mut seen = vec![];
        for y in [row, 2, 3, 1] {
            if !seen.contains(&y) {
                seen.push(y)
            }
        }
        seen.into_iter()
            .flat_map(|y| columns.iter().copied().map(move |x| (x, y)))
            .collect::<Vec<_>>()
    };
    let mut held = Vec::new();
    for &id in team {
        if g.world[id].position_y > 0 {
            continue;
        }
        let outgoing = g.world.players[seat]
            .board
            .keys()
            .into_iter()
            .find(|other| {
                g.world[*other].position_y > 0
                    && benchable(g, *other)
                    && pokemon::does_count_for_team_size(g, *other)
                    && !team.contains(other)
            });
        let pos = outgoing
            .map(|out| (g.world[out].position_x, g.world[out].position_y))
            .or_else(|| {
                squares(if g.world[id].range <= 1. {
                    3
                } else {
                    ranged_row
                })
                .into_iter()
                .find(|(x, y)| {
                    crate::models::player::get_pokemon_at(&g.world, seat, *x, *y).is_none()
                })
            });
        if let Some((x, y)) = pos {
            move_unit(g, seat, id, x, y)
        }
    }
    let meta_pos = meta_deploy_enabled();
    let carry_cols = [0, 7, 1, 6, 2, 5, 3, 4];
    let tank_cols = [3, 4, 2, 5, 1, 6, 0, 7];
    for &id in team {
        if g.world[id].position_y == 0 {
            continue;
        }
        let u = &g.world[id];
        let is_melee = u.range <= 1.;
        let pref_row = if is_melee { 3 } else { ranged_row };
        let pos = if meta_pos {
            let cols = if is_melee { &tank_cols } else { &carry_cols };
            let mut rows = vec![];
            for y in [pref_row, 2, 3, 1] {
                if !rows.contains(&y) {
                    rows.push(y);
                }
            }
            rows.into_iter()
                .flat_map(|y| cols.iter().copied().map(move |x| (x, y)))
                .find(|(x, y)| {
                    !held.contains(&(*x, *y))
                        && crate::models::player::get_pokemon_at(&g.world, seat, *x, *y)
                            .is_none_or(|target| team.contains(&target))
                })
        } else {
            squares(pref_row)
                .into_iter()
                .find(|(x, y)| {
                    !held.contains(&(*x, *y))
                        && crate::models::player::get_pokemon_at(&g.world, seat, *x, *y)
                            .is_none_or(|target| team.contains(&target))
                })
        };
        if let Some((x, y)) = pos {
            if (g.world[id].position_x, g.world[id].position_y) != (x, y) {
                move_unit(g, seat, id, x, y)
            }
            held.push((g.world[id].position_x, g.world[id].position_y))
        }
    }

}
pub(super) fn deploy(g: &mut Game, seat: Seat, plan: &Plan, pol: &Policy) -> Vec<Pid> {
    let slots = cap(g, seat);
    let mut team = select_team(
        g,
        &g.world.players[seat].board.keys(),
        slots,
        plan,
        pol,
        g.state.stage_level >= 16. && pol.late_lineup > 0.,
    );
    team.sort_by(|a, b| power(g, *b, pol).total_cmp(&power(g, *a, pol)));
    let mut rows = [0; 4];
    let columns = if plan.style == "spread" {
        [1, 6, 3, 4, 0, 7, 2, 5]
    } else {
        [3, 4, 2, 5, 1, 6, 0, 7]
    };
    if pol.legal_formation > 0. {
        deploy_lineup(
            g,
            seat,
            &team,
            &columns,
            if plan.style == "front" { 2 } else { 1 },
        );
        super::board_model::refine_lineup(g, seat, pol);
        return team;
    }
    for &id in &team {
        let unit = &g.world[id];
        let y = if unit.range == 1. {
            3
        } else if plan.style == "front" {
            2
        } else {
            1
        };
        let x = columns[rows[y as usize] % 8];
        rows[y as usize] += 1;
        if (unit.position_x, unit.position_y) == (x, y) {
            continue;
        }
        if unit.position_y == 0
            && crate::models::player::get_pokemon_at(&g.world, seat, x, y).is_none()
            && crate::game::room::get_team_size(g, seat) >= slots as f64
        {
            if let Some(out) = g.world.players[seat]
                .board
                .keys()
                .into_iter()
                .find(|p| g.world[*p].position_y > 0 && !team.contains(p) && benchable(g, *p))
            {
                move_unit(
                    g,
                    seat,
                    id,
                    g.world[out].position_x,
                    g.world[out].position_y,
                );
            }
        }
        move_unit(g, seat, id, x, y);
    }
    super::board_model::refine_lineup(g, seat, pol);
    team
}
pub fn deploy_craft_lineup(g: &mut Game, seat: Seat, plan: &Plan, policy: &Policy) {
    deploy(g, seat, plan, policy);
}

pub fn item_planner_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_ITEM_PLANNER").as_deref() == Ok("1"))
}

fn recipe(a: Item, b: Item) -> Option<Item> {
    RECIPES.iter().find(|(_, x, y)| (*x == a && *y == b) || (*x == b && *y == a)).map(|r| r.0)
}

/// Builds completed items from bag components by elite recipe fit. Every candidate is a final item on a unit:
/// a bag component that completes the component a unit already holds, a pair of bag components onto a unit
/// holding none, or a completed bag item. The best (item fit to the unit's family, carry weight) goes first, so
/// components never meet on the wrong unit. Single components wait in the bag until stage 20.
pub fn plan_items(g: &mut Game, seat: Seat, pol: &Policy) {
    let prior = crate::worker::human_meta::recipe_prior();
    static CFG: OnceLock<(f64, f64)> = OnceLock::new();
    let (carry_weight, park_stage) = *CFG.get_or_init(|| {
        let var = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        (var("PAC_PLANNER_CARRY", 0.15), var("PAC_PLANNER_PARK_STAGE", 20.0))
    });
    let arch = g.state.players[seat].archetype;
    for _ in 0..12 {
        let inv = g.world.players[seat].items.clone();
        let comps: Vec<Item> = inv.iter().copied().filter(|i| ITEM_COMPONENTS.contains(i)).collect();
        let mut best: Option<(f64, Vec<Item>, Pid)> = None;
        for uid in active(g, seat) {
            let u = &g.world[uid];
            if u.items.len() >= 3 || !data::data().units.get(&u.name).is_some_and(|d| d.can_hold_items) {
                continue;
            }
            let held = u.items.values();
            let carry = (power(g, uid, pol) / 40.0).clamp(0.0, 2.0) * carry_weight + held.len() as f64 * 0.05;
            let fit = |it: Item| {
                arch.and_then(|a| super::archetype_commit::item_fit(a, u.name, it))
                    .unwrap_or(prior.fit(u.name.as_str(), it.as_str()) as f64)
                    + carry
            };
            let mut options: Vec<(Item, Vec<Item>)> = Vec::new();
            if let Some(&c) = held.iter().find(|i| ITEM_COMPONENTS.contains(i)) {
                for &d in &comps {
                    if let Some(res) = recipe(c, d) {
                        options.push((res, vec![d]));
                    }
                }
            } else {
                for (i, &a) in comps.iter().enumerate() {
                    for &b in &comps[i + 1..] {
                        if let Some(res) = recipe(a, b) {
                            options.push((res, vec![a, b]));
                        }
                    }
                }
            }
            for &it in &inv {
                if !ITEM_COMPONENTS.contains(&it) && !UNHOLDABLE_ITEMS.contains(&it) {
                    options.push((it, vec![it]));
                }
            }
            for (res, parts) in options {
                if held.contains(&res) {
                    continue;
                }
                let sc = fit(res);
                if best.as_ref().is_none_or(|b| sc > b.0) {
                    best = Some((sc, parts, uid));
                }
            }
        }
        let Some((_, parts, uid)) = best else { break };
        let before = g.world.players[seat].items.len();
        for it in parts {
            equip(g, seat, it, uid);
        }
        if g.world.players[seat].items.len() == before {
            break;
        }
    }
    if g.state.stage_level < park_stage {
        return;
    }
    for item in g.world.players[seat].items.clone() {
        if !ITEM_COMPONENTS.contains(&item) {
            continue;
        }
        let target = active(g, seat)
            .into_iter()
            .filter(|&id| {
                let u = &g.world[id];
                u.items.len() < 3 && !u.items.values().iter().any(|i| ITEM_COMPONENTS.contains(i))
            })
            .max_by(|&a, &b| power(g, a, pol).total_cmp(&power(g, b, pol)));
        if let Some(uid) = target {
            equip(g, seat, item, uid);
        }
    }
}

pub fn item_picker_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_ITEM_PICKER").as_deref() == Ok("1"))
}

/// How well picking `item` serves the current board under the elite recipe prior. A completed item scores its
/// best fit on a fielded unit with a free slot. A component scores the best recipe it completes with a component
/// a fielded unit holds or one in the bag, and otherwise 60% of the best recipe it could start on that unit.
/// Each fit adds a carry term so strong units are preferred.
pub fn item_pick_value(g: &Game, seat: Seat, item: Item) -> f64 {
    let prior = crate::worker::human_meta::recipe_prior();
    let bag: Vec<Item> = g.world.players[seat].items.iter().copied().filter(|i| ITEM_COMPONENTS.contains(i)).collect();
    let arch = g.state.players[seat].archetype;
    let mut best = 0.0f64;
    for uid in active(g, seat) {
        let u = &g.world[uid];
        if u.items.len() >= 3 || !data::data().units.get(&u.name).is_some_and(|d| d.can_hold_items) {
            continue;
        }
        let held = u.items.values();
        let carry = (power(g, uid, &Policy::default()) / 40.0).clamp(0.0, 2.0) * 0.5;
        let fit = |it: Item| {
            arch.and_then(|a| super::archetype_commit::item_fit(a, u.name, it))
                .unwrap_or(prior.fit(u.name.as_str(), it.as_str()) as f64)
        };
        let value = if !ITEM_COMPONENTS.contains(&item) {
            if held.contains(&item) { 0.0 } else { fit(item) }
        } else {
            let partners = held.iter().copied().filter(|i| ITEM_COMPONENTS.contains(i)).chain(bag.iter().copied());
            let now = partners.filter_map(|p| recipe(p, item)).map(fit).fold(0.0, f64::max);
            let later = RECIPES.iter().filter(|(_, a, b)| *a == item || *b == item).map(|r| fit(r.0)).fold(0.0, f64::max) * 0.6;
            now.max(later)
        };
        best = best.max(value + carry * value.min(1.0));
    }
    best
}

pub fn assemble_meta_items(g: &mut Game, seat: Seat, pol: &Policy) {
    if item_planner_enabled() {
        plan_items(g, seat, pol);
        return;
    }
    if !meta_deploy_enabled() {
        return;
    }
    let meta = crate::worker::human_meta::human_meta_prior();
    // 1. Combine component pairs in bag onto the highest BiS active carry with <3 items
    for _ in 0..4 {
        let inv = g.world.players[seat].items.clone();
        let mut best_combo: Option<(f64, Item, Item, Pid)> = None;
        let units: Vec<Pid> = active(g, seat)
            .into_iter()
            .filter(|&id| g.world[id].items.len() < 3)
            .collect();
        if units.is_empty() {
            break;
        }
        for &(res, a, b) in RECIPES.iter() {
            let has_pair = if a == b {
                inv.iter().filter(|&&x| x == a).count() >= 2
            } else {
                inv.contains(&a) && inv.contains(&b)
            };
            if !has_pair {
                continue;
            }
            for &uid in &units {
                let u = &g.world[uid];
                let bis = meta.bis_item_score(u.name.as_str(), res.as_str()) as f64;
                let carry_w = (power(g, uid, pol) / 40.0).clamp(0.0, 2.0)
                    + (u.items.len() as f64) * 0.25;
                let sc = bis * 2.5 + item_value(res) * 0.15 + carry_w * 0.45;
                if best_combo.as_ref().is_none_or(|b0| sc > b0.0) {
                    best_combo = Some((sc, a, b, uid));
                }
            }
        }
        if let Some((_, a, b, uid)) = best_combo {
            equip(g, seat, a, uid);
            if g.world[uid].items.len() < 3 && g.world.players[seat].items.contains(&b) {
                equip(g, seat, b, uid);
            }
        } else {
            break;
        }
    }
    // 2. Equip remaining completed items (and at stage >=20 leftover components) onto best BiS carry
    let stage = g.state.stage_level;
    let inv = g.world.players[seat].items.clone();
    for item in inv {
        if UNHOLDABLE_ITEMS.contains(&item) {
            continue;
        }
        if ITEM_COMPONENTS.contains(&item) && stage < 20.0 {
            continue;
        }
        let units: Vec<Pid> = active(g, seat)
            .into_iter()
            .filter(|&id| g.world[id].items.len() < 3)
            .collect();
        let best_u = units.into_iter().max_by(|&a, &b| {
            let ua = &g.world[a];
            let ub = &g.world[b];
            let sa = (meta.bis_item_score(ua.name.as_str(), item.as_str()) as f64) * 2.5
                + (power(g, a, pol) / 40.0).clamp(0.0, 2.0) * 0.45
                + (ua.items.len() as f64) * 0.25;
            let sb = (meta.bis_item_score(ub.name.as_str(), item.as_str()) as f64) * 2.5
                + (power(g, b, pol) / 40.0).clamp(0.0, 2.0) * 0.45
                + (ub.items.len() as f64) * 0.25;
            sa.total_cmp(&sb)
        });
        if let Some(uid) = best_u {
            if g.world.players[seat].items.contains(&item) {
                equip(g, seat, item, uid);
            }
        }
    }
}

/// Extra pull toward a trait: the measured weights scaled by `traitTable`, plus one trait named by `favorTrait`.
/// The weights are policy settings (`traitWeight<Trait>`, hundredths) so experiments can change them without a
/// rebuild. Their defaults are the gains over Craft v9 from favouring each trait (trait-arms-v9, 1,024 games
/// each), in placement points / 4, with gains under one point set to zero.
pub fn trait_weight(pol: &Policy, t: Synergy) -> f64 {
    let weights = [pol.trait_weight_normal, pol.trait_weight_flying, pol.trait_weight_field, pol.trait_weight_dark, pol.trait_weight_ground, pol.trait_weight_psychic, pol.trait_weight_grass, pol.trait_weight_bug, pol.trait_weight_water, pol.trait_weight_aquatic, pol.trait_weight_poison, pol.trait_weight_fairy, pol.trait_weight_fighting, pol.trait_weight_fire, pol.trait_weight_ghost, pol.trait_weight_rock, pol.trait_weight_monster, pol.trait_weight_amorphous, pol.trait_weight_wild, pol.trait_weight_sound, pol.trait_weight_flora, pol.trait_weight_steel, pol.trait_weight_electric, pol.trait_weight_ice, pol.trait_weight_baby, pol.trait_weight_human, pol.trait_weight_dragon, pol.trait_weight_light, pol.trait_weight_gourmet, pol.trait_weight_fossil, pol.trait_weight_artificial];
    let index = Synergy::ALL.iter().position(|s| *s == t).unwrap_or(0);
    pol.trait_table * (weights.get(index).copied().unwrap_or(0.) / 100.) + f64::from(pol.favor_trait as usize == index + 1)
}
