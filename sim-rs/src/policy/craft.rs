use super::{Plan, Policy, scoring::*};
use crate::{
    data,
    enums::*,
    game::{Game, Seat, commands::{dispatch,Command}},
    models::pokemon::Pid,
};
type Holders = Vec<(Pid, Vec<Item>)>;
#[derive(Clone)]
struct Craft {
    id: usize,
    result: Item,
    a: Item,
    b: Item,
    loose: Vec<Item>,
    held: Option<Item>,
    score: f64,
}
fn measured(
    g: &Game,
    i: Item,
    id: Pid,
    items: &[Item],
    peers: &Holders,
    round: f64,
    craft: bool,
) -> Option<f64> {
    let effects = &ITEM_MEASURE[usize::from(round == 2.)];
    let role = effects["role"].get(i.as_str())?;
    let u = &g.world[id];
    let who = if peers.iter().all(|(id, _)| g.world[*id].max_hp <= u.max_hp) {
        "tank"
    } else if peers.iter().all(|(id, _)| g.world[*id].atk <= u.atk) {
        "striker"
    } else {
        "other"
    };
    let base = role[who].as_f64()?;
    let stars = effects["stars"][u.stars.min(3.).to_string()]
        .as_f64()
        .unwrap_or(1.);
    let n = items
        .iter()
        .filter(|i| !ITEM_COMPONENTS.contains(i))
        .count()
        .min(2);
    let held = effects["held"][n.to_string()].as_f64().unwrap_or(1.);
    Some(if craft {
        3. + 100. * (base * stars * held)
    } else {
        100. * base * stars * held
    })
}
pub(super) fn measured_holder(
    g: &Game,
    i: Item,
    id: Pid,
    peers: &[Pid],
    p: &Policy,
) -> Option<f64> {
    let h = peers
        .iter()
        .map(|u| (*u, g.world[*u].items.values()))
        .collect();
    measured(
        g,
        i,
        id,
        &g.world[id].items.values(),
        &h,
        p.item_table,
        false,
    )
}
pub(super) fn measured_item(g: &Game, seat: Seat, i: Item, p: &Policy) -> Option<f64> {
    let field: Vec<_> = g.world.players[seat]
        .board
        .keys()
        .into_iter()
        .filter(|id| g.world[*id].position_y > 0 && g.world[*id].can_hold_items)
        .collect();
    let best = |item| {
        field
            .iter()
            .filter(|id| g.world[**id].items.len() < 3 && !g.world[**id].items.has(item))
            .fold(0_f64, |best, &id| {
                best.max(measured_holder(g, item, id, &field, p).unwrap_or(0.))
            })
    };
    if ITEM_MEASURE[usize::from(p.item_table == 2.)]["role"]
        .get(i.as_str())
        .is_some()
    {
        return Some(best(i));
    }
    if !ITEM_COMPONENTS.contains(&i) {
        return None;
    }
    let mut owned = g.world.players[seat].items.clone();
    for id in &field {
        owned.extend(g.world[*id].items.values())
    }
    let mut ready = 0_f64;
    let mut later = vec![];
    for &(r, a, b) in RECIPES
        .iter()
        .filter(|(r, _, _)| !UNHOLDABLE_ITEMS.contains(r))
    {
        let partner = if i == a {
            b
        } else if i == b {
            a
        } else {
            continue;
        };
        let v = best(r);
        if owned.contains(&partner) {
            ready = ready.max(v)
        } else {
            later.push(v)
        }
    }
    later.sort_by(|a, b| b.total_cmp(a));
    Some(ready.max(later.iter().take(3).sum::<f64>() / later.len().clamp(1, 3) as f64 / 2.))
}
pub fn carousel_item_value(g: &Game, seat: Seat, i: Item, plan: &Plan, pol: &Policy) -> f64 {
    if g.state.players[seat].policy_measured_items {
        let mut active=pol.clone();active.item_table=g.room.policy_item_round;
        if let Some(value) = measured_item(g, seat, i, &active) {
            return value;
        }
    }
    let p = &g.world.players[seat];
    let mut owned = p.items.clone();
    for id in p.board.keys() {
        owned.extend(g.world[id].items.values())
    }
    let mut value = item_value(i);
    for &(r, a, b) in RECIPES
        .iter()
        .filter(|(r, _, _)| synergy_given_by_item(*r).is_none())
    {
        let partner = if i == a {
            b
        } else if i == b {
            a
        } else {
            continue;
        };
        if owned.contains(&partner) {
            value = value.max(item_value(r) - item_value(partner) / 2.);
        }
    }
    if let Some(t) = synergy_given_by_item(i) {
        value += if data::synergy_thresholds(t).contains(&(p.synergy(t) + 1.)) {
            6.
        } else if plan.traits.iter().any(|s| s == t.as_str()) {
            2.
        } else {
            0.
        };
    }
    value
}
fn holder(
    g: &Game,
    hs: &Holders,
    idx: usize,
    r: Item,
    held: Option<Item>,
    p: &Policy,
    counts: &crate::js::OrderedMap<Synergy, f64>,
    plan: &Plan,
) -> f64 {
    let (id, items) = &hs[idx];
    let u = &g.world[*id];
    if items.contains(&r) || held.is_none() && items.len() >= 3 || !u.can_hold_items {
        return f64::NEG_INFINITY;
    }
    if p.item_table > 0. {
        if let Some(v) = measured(g, r, *id, items, hs, p.item_table, true) {
            return v;
        }
    }
    if let Some(t) = synergy_given_by_item(r) {
        let owns = |(id, it): &(Pid, Vec<Item>)| {
            g.world[*id].types.has(t) || it.iter().any(|i| synergy_given_by_item(*i) == Some(t))
        };
        if owns(&hs[idx])
            || g.state.special_game_rule != Some(SpecialGameRule::FAMILY_OUTING)
                && hs
                    .iter()
                    .any(|h| family(g.world[h.0].name) == family(u.name) && owns(h))
        {
            return f64::NEG_INFINITY;
        }
        let n = counts.get(t).unwrap_or(0.);
        let tiers = data::synergy_thresholds(t);
        let pref = plan.traits.iter().any(|s| s == t.as_str());
        let gain = if let Some(x) = tiers.iter().position(|x| *x == n + 1.) {
            6. + x as f64 * 3. + if pref { 2. } else { 0. }
        } else if pref && n >= 1. && tiers.contains(&(n + 2.)) {
            2.5
        } else {
            f64::NEG_INFINITY
        };
        return gain + ((u.stars - 1.) / 2.).min(1.)
            - if items.len() == 2 && held.is_none() {
                0.5
            } else {
                0.
            };
    }
    use Item::*;
    let guard = matches!(
        r,
        ROCKY_HELMET | POKE_DOLL | ASSAULT_VEST | MAX_REVIVE | STICKY_BARB | KINGS_ROCK
    ) || stat(r, Stat::DEF) + stat(r, Stat::SPE_DEF) >= 12.;
    let back = u.position_y < 3 && u.range > 1.;
    let role = if guard {
        ((u.max_hp / 120. + (u.def + u.spe_def) / 14.) * 0.85).min(2.8)
            + if u.position_y == 3 { 1.7 } else { -1. }
    } else if matches!(
        r,
        SOUL_DEW | CHOICE_SPECS | AQUA_EGG | POKEMONOMICON | POWER_LENS | REAPER_CLOTH | STAR_DUST
    ) {
        (if back { 1.7 } else { 0. }) + if u.max_pp >= 60. { 1. } else { -0.8 }
    } else if matches!(
        r,
        MUSCLE_BAND
            | PUNCHING_GLOVE
            | RAZOR_FANG
            | RAZOR_CLAW
            | SCOPE_LENS
            | DEEP_SEA_TOOTH
            | RED_ORB
    ) {
        ((u.atk / 7. + u.speed / 40.) * 0.8).min(3.2) + if back { 0.8 } else { 0. }
    } else {
        1.
    };
    let dur = stat(r, Stat::HP) / 65. + (stat(r, Stat::DEF) + stat(r, Stat::SPE_DEF)) / 22.;
    let dmg = stat(r, Stat::AP) / 28. + stat(r, Stat::ATK) / 12. + stat(r, Stat::PP) / 38.;
    let upgrades = (u.stars - 1.) * 0.65 + if held.is_some() { 0.6 } else { 0. }
        - if held.is_none() && items.len() == 2 && p.item_stack == 0. {
            0.35
        } else {
            0.
        };
    let stack = if p.item_stack > 0. {
        (if hs
            .iter()
            .all(|(id, it)| it.len() >= 3 || g.world[*id].max_hp <= u.max_hp)
        {
            3.
        } else {
            0.
        }) + items
            .iter()
            .filter(|i| !ITEM_COMPONENTS.contains(i))
            .count() as f64
            * 0.8
    } else {
        0.
    };
    2. + dur
        + dmg
        + role
        + upgrades
        + match r {
            ABILITY_SHIELD | MAX_REVIVE | SOUL_DEW | SHELL_BELL => 3.,
            KINGS_ROCK | SHINY_CHARM | LOADED_DICE => 2.,
            _ => 0.,
        }
        + stack
        + if p.item_meta > 0. && matches!(r, SOUL_DEW | MUSCLE_BAND | SHELL_BELL | KINGS_ROCK) {
            2.
        } else {
            0.
        }
}
fn options(
    g: &Game,
    inv: &[Item],
    hs: &Holders,
    counts: &crate::js::OrderedMap<Synergy, f64>,
    plan: &Plan,
    p: &Policy,
) -> Vec<Craft> {
    let mut out = vec![];
    for &(r, a, b) in RECIPES
        .iter()
        .filter(|(r, _, _)| !UNHOLDABLE_ITEMS.contains(r))
    {
        let has = |i| ITEM_COMPONENTS.contains(&i) && inv.contains(&i);
        if !has(a) && !has(b) {
            continue;
        }
        for (id, (_, items)) in hs.iter().enumerate() {
            let mut add = |held, loose| {
                let score = holder(g, hs, id, r, held, p, counts, plan);
                if score >= 3. {
                    out.push(Craft {
                        id,
                        result: r,
                        a,
                        b,
                        loose,
                        held,
                        score,
                    });
                }
            };
            if let Some(&item) = items.iter().find(|i| ITEM_COMPONENTS.contains(i)) {
                let partner = if item == a {
                    Some(b)
                } else if item == b {
                    Some(a)
                } else {
                    None
                };
                if let Some(i) = partner.filter(|x| has(*x)) {
                    add(Some(item), vec![i]);
                }
            }
            if has(a) && has(b) && (a != b || inv.iter().filter(|i| **i == a).count() >= 2) {
                add(None, vec![a, b]);
            }
        }
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}
pub(super) fn run(g: &mut Game, seat: Seat, plan: &Plan, p: &Policy) {
    for step in 0..4 {
        let player = &g.world.players[seat];
        let hs: Holders = player
            .board
            .keys()
            .into_iter()
            .filter(|id| g.world[*id].position_y > 0 && g.world[*id].can_hold_items)
            .map(|id| (id, g.world[id].items.values()))
            .collect();
        let inv = &player.items;
        if !inv.iter().any(|i| ITEM_COMPONENTS.contains(i)) {
            break;
        }
        let counts = &player.synergies;
        let options_all = options(g, inv, &hs, counts, plan, p);
        let look = p.combat_craft > 0. && step == 0 && g.state.stage_level >= 20.;
        let first = options_all.first().map(|c| c.result);
        let other = if look && options_all.iter().take(10).all(|c| Some(c.result) == first) {
            options_all
                .iter()
                .find(|c| Some(c.result) != first)
                .cloned()
        } else {
            None
        };
        let score_option = |c: Craft| {
            let mut next = inv.clone();
            for i in &c.loose {
                crate::game::utils::remove_in_array(&mut next, i);
            }
            let mut holders = hs.clone();
            let items = &mut holders[c.id].1;
            if let Some(h) = c.held {
                crate::game::utils::remove_in_array(items, &h);
            }
            items.push(c.result);
            let mut next_counts = counts.clone();
            if let Some(t) = synergy_given_by_item(c.result) {
                next_counts.set(t, next_counts.get(t).unwrap_or(0.) + 1.);
            }
            let value = c.score
                + options(g, &next, &holders, &next_counts, plan, p)
                    .first()
                    .map_or(0., |n| n.score)
                    * 0.62;
            (c, value)
        };
        let mut ranked: Vec<_> = options_all.into_iter().take(10).map(score_option).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Some(other) = other {
            ranked.push(score_option(other))
        }
        let probe = if look {
            combat_probe(g, seat, &hs, &ranked)
        } else {
            None
        };
        if let Some(i) = probe {
            let entry = ranked.remove(i);
            ranked.truncate(10 - usize::from(i < 10));
            ranked.insert(0, entry)
        } else {
            ranked.truncate(10)
        }
        let mut crafted = false;
        for (c, _) in ranked {
            let spent = c.loose[0];
            let before = g.world.players[seat]
                .items
                .iter()
                .filter(|i| **i == spent)
                .count();
            let id = hs[c.id].0;
            if c.held.is_some() {
                equip(g, seat, spent, id)
            } else {
                dispatch(g,Command::DragDropCombine{player:seat,item_a:c.a,item_b:c.b})
            }
            crafted = g.world.players[seat]
                .items
                .iter()
                .filter(|i| **i == spent)
                .count()
                < before;
            if crafted {
                if c.held.is_none() {
                    equip(g, seat, c.result, id)
                }
                break;
            }
        }
        if !crafted {
            break;
        }
    }
}
fn combat_probe(g: &mut Game, s: Seat, hs: &Holders, ranked: &[(Craft, f64)]) -> Option<usize> {
    use super::{
        late_combat::{fight, opponents},
        tactics::capture_side,
    };
    use crate::game::pve;
    let stage = g.state.stage_level;
    let life = g.world.players[s].life;
    if ranked.len() < 2
        || stage < 20.
        || pve::pve_stage(g, stage).is_some()
        || stage < 24. && life > 56.
        || active(g, s).len() < 5
    {
        return None;
    }
    let side = capture_side(g, s);
    let project = |c: &Craft| {
        let holder = &g.world[hs[c.id].0];
        let on_drop = |i: Item| {
            data::data()
                .item_effects
                .get(&i)
                .is_some_and(|e| e.iter().any(|h| h.base == "OnItemDroppedEffect"))
        };
        if holder.evolution_rule == "item"
            || !holder.can_hold_items
            || holder.items.has(c.result)
            || SCARVES.contains(&c.result)
            || on_drop(c.result)
            || data::data()
                .passive_effects
                .get(&holder.passive)
                .is_some_and(|e| e.iter().any(|h| h.base == "OnItemDroppedEffect"))
            || c.loose.iter().any(|i| on_drop(*i))
        {
            return None;
        }
        let mut board = side.clone();
        let unit = board
            .units
            .iter_mut()
            .find(|u| u.id == holder.id && u.y > 0.)?;
        if let Some(held) = c.held {
            let ix = unit
                .items
                .iter()
                .position(|s| Item::parse(s).is_some_and(|i| ITEM_COMPONENTS.contains(&i)))?;
            if unit.items[ix] != held.as_str() {
                return None;
            }
            unit.items.remove(ix);
        }
        if unit.items.len() >= 3 {
            return None;
        }
        for part in &c.loose {
            let ix = board.items.iter().position(|i| i == part.as_str())?;
            board.items.remove(ix);
        }
        unit.items.push(c.result.as_str().to_string());
        Some(board)
    };
    let before = project(&ranked[0].0)?;
    let mut seen = std::collections::HashSet::new();
    let options: Vec<_> = ranked
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, (c, v))| {
            if *v < ranked[0].1 - 2.8 || !seen.insert((c.result, c.id, c.held)) {
                return None;
            }
            Some((i, project(c)?))
        })
        .collect();
    let first = options.first()?;
    let second = options
        .iter()
        .skip(1)
        .find(|(i, _)| ranked[*i].0.result != ranked[first.0].0.result)
        .or(options.get(1));
    let threats = opponents(g, s, 5);
    if threats.is_empty() {
        return None;
    }
    let rule = g.state.special_game_rule;
    let seed = stage * 347. + g.world.players[s].money * 11.;
    let evaluate = |side: &crate::models::player::Side, confirm: bool| {
        let mut outcomes = vec![];
        for i in 0..2 {
            let (swing, delta, outcome) = fight(
                side,
                threats.get(i).unwrap_or(&threats[0]),
                stage,
                rule,
                seed + i as f64 * 13. + if confirm { 503. } else { 0. },
                (i == 1) != confirm,
            )?;
            outcomes.push((
                swing + delta as f64 * 0.3,
                outcome != 1 && -swing >= life,
                outcome,
            ))
        }
        Some(outcomes)
    };
    let gain = |base: &[(f64, bool, i32)], next: &[(f64, bool, i32)]| {
        if next.iter().zip(base).any(|(n, b)| n.1 && !b.1 || n.2 < b.2) {
            return f64::NEG_INFINITY;
        }
        next.iter().zip(base).fold(0., |sum, (n, b)| {
            sum + n.0 - b.0 + if b.1 && !n.1 { 8. } else { 0. }
        }) / next.len() as f64
    };
    let baseline = evaluate(&before, false)?;
    let mut best = None;
    for opt in std::iter::once(first).chain(second) {
        if let Some(next) = evaluate(&opt.1, false) {
            let v = gain(&baseline, &next);
            if v >= 2.2 && best.is_none_or(|(_, gain)| v > gain) {
                best = Some((opt, v))
            }
        }
    }
    let (best, _) = best?;
    (gain(&evaluate(&before, true)?, &evaluate(&best.1, true)?) >= 1.5).then_some(best.0)
}
