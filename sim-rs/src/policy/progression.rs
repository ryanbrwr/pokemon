//! Compare visible shop packages with upgrades and the next usable team slot.
use super::{
    Plan, Policy,
    scoring::{benchable, cap, family, score, select_team},
};
use crate::{
    data::data,
    enums::*,
    game::{
        Game, Seat,
        data::game_data,
        models::experience,
        pokemon::{
            self,
            factory::{Custom, create_pokemon_from_name},
        },
        shop, utils,
    },
    models::pokemon::Pid,
};
#[derive(Clone, Debug, Default)]
pub struct Progression {
    pub(super) purchases: Vec<(Pkm, usize)>,
    pub(super) protected: Vec<Pkm>,
    pub(super) save: f64,
    pub(super) next: bool,
}
#[derive(Clone, Copy)]
struct Route {
    offer: Pid,
    now: Pid,
    future: Pid,
    count: usize,
    cost: f64,
    remaining: usize,
}
fn forecast(g: &mut Game, id: Pid, stock: &[Pid]) -> Option<(Pid, usize)> {
    let u = &g.world[id];
    if u.evolution_rule != "count" || u.evolution == Pkm::DEFAULT {
        return None;
    }
    let (evolution, n) = (u.evolution, u.name);
    let evo = create_pokemon_from_name(g, evolution, Custom::None);
    if let Some(&key) = stock
        .iter()
        .find(|&&key| g.world[key].position_y > 0 && !g.world[key].items.is_empty())
    {
        for i in g.world[key].items.values() {
            g.world[evo].items.add(i);
        }
    }
    Some((evo, data().units[&n].number_required? as usize))
}
fn gain(
    g: &Game,
    plan: &Plan,
    p: &Policy,
    base: &[Pid],
    value: f64,
    capacity: usize,
    enter: &[Pid],
) -> f64 {
    let replaced = |id: Pid| {
        enter.iter().any(|&next| {
            family(g.world[next].name) == family(g.world[id].name)
                && g.world[next].stars > g.world[id].stars
        })
    };
    if base.iter().any(|&id| replaced(id) && !benchable(g, id)) {
        return f64::NEG_INFINITY;
    }
    let remain: Vec<_> = base.iter().copied().filter(|&id| !replaced(id)).collect();
    let remove = (remain.len() + enter.len()).saturating_sub(capacity);
    let test = |removed: &[Pid]| {
        let team: Vec<_> = remain
            .iter()
            .copied()
            .filter(|id| !removed.contains(id))
            .chain(enter.iter().copied())
            .collect();
        score(g, &team, plan, p) - value
    };
    if remove == 0 {
        return test(&[]);
    }
    let mut best = f64::NEG_INFINITY;
    for (i, &a) in remain.iter().enumerate() {
        if !benchable(g, a) {
            continue;
        }
        if remove == 1 {
            best = best.max(test(&[a]))
        } else if remove == 2 {
            for &b in &remain[i + 1..] {
                if benchable(g, b) {
                    best = best.max(test(&[a, b]))
                }
            }
        }
    }
    best
}
pub(super) fn refresh(
    g: &mut Game,
    s: Seat,
    plan: &Plan,
    p: &Policy,
    hold: f64,
    desired: f64,
) -> Option<Progression> {
    let owned = g.world.players[s].board.keys();
    let slots = cap(g, s);
    let lineup = select_team(g, &owned, slots, plan, p, false);
    let level = g.world.players[s].level;
    let cash = g.world.players[s].money;
    let hp = g.world.players[s].life;
    let stage = g.state.stage_level;
    let can_level = experience::can_level_up(g, s);
    let gap = game_data()
        .exp_table
        .get(&(level as i32))
        .copied()
        .unwrap_or(f64::INFINITY)
        - g.world.players[s].experience;
    let rule = g.state.special_game_rule;
    let projected = if can_level && (level < desired || p.lineup_progression == 2. && stage >= 14.)
    {
        utils::max_team_size(level + 1., rule) as usize
    } else {
        slots
    };
    let offers: Vec<_> = g.state.players[s]
        .shop
        .clone()
        .into_iter()
        .filter(|n| *n != Pkm::DEFAULT)
        .map(|n| {
            (
                create_pokemon_from_name(g, n, Custom::None),
                shop::get_buy_price(g, n, rule),
            )
        })
        .collect();
    if stage < 8. || hp <= (stage / 2.).ceil() + 12. || lineup.len() < 4 {
        return None;
    }
    let mut groups: Vec<(Pkm, Vec<Pid>)> = vec![];
    for &id in &owned {
        let u = &g.world[id];
        if u.items.has(Item::EVIOLITE) {
            continue;
        }
        if let Some((_, list)) = groups.iter_mut().find(|(n, _)| *n == u.name) {
            list.push(id)
        } else {
            groups.push((u.name, vec![id]))
        }
    }
    let current = score(g, &lineup, plan, p);
    let mut next = lineup.clone();
    let mut next_score = current;
    if lineup.len() < projected {
        for &id in &owned {
            if g.world[id].position_y != 0
                || lineup.contains(&id)
                || !pokemon::can_be_placed(g, id)
                || !pokemon::does_count_for_team_size(g, id)
                || lineup
                    .iter()
                    .any(|key| family(g.world[*key].name) == family(g.world[id].name))
            {
                continue;
            }
            let mut team = lineup.clone();
            team.push(id);
            let v = score(g, &team, plan, p);
            if v > next_score {
                next = team;
                next_score = v
            }
        }
    }
    let mut offered: Vec<(Pkm, Pid, f64, usize)> = vec![];
    for (id, cost) in offers {
        if !pokemon::can_be_placed(g, id) || !pokemon::does_count_for_team_size(g, id) {
            continue;
        }
        let n = g.world[id].name;
        if let Some(o) = offered.iter_mut().find(|o| o.0 == n) {
            o.3 += 1
        } else {
            offered.push((n, id, cost, 1))
        }
    }
    let spend = (cash - hold).max(0.);
    let mut routes = vec![];
    for (n, id, cost, qty) in offered {
        if cost > spend {
            continue;
        }
        let stock = groups
            .iter()
            .find(|grp| grp.0 == n)
            .map_or(&[][..], |grp| grp.1.as_slice());
        let evolved = forecast(g, id, stock);
        let missing = evolved
            .map_or(1, |e| e.1)
            .saturating_sub(stock.len())
            .max(1);
        let available = qty.min(missing);
        for count in [1, available]
            .into_iter()
            .take(if available == 1 { 1 } else { 2 })
        {
            if cost * count as f64 <= spend {
                let remaining = missing.saturating_sub(count);
                let future = evolved.map_or(id, |e| e.0);
                routes.push(Route {
                    offer: id,
                    count,
                    cost: cost * count as f64,
                    now: if remaining == 0 { future } else { id },
                    future,
                    remaining,
                })
            }
        }
    }
    let eval = |rs: &[Route]| {
        let now = gain(
            g,
            plan,
            p,
            &lineup,
            current,
            slots,
            &rs.iter().map(|r| r.now).collect::<Vec<_>>(),
        );
        let future = gain(
            g,
            plan,
            p,
            &next,
            next_score,
            projected,
            &rs.iter().map(|r| r.future).collect::<Vec<_>>(),
        );
        let confidence = rs.iter().fold(1., |v, r| {
            if r.remaining == 0 {
                v
            } else if stage >= 23. && r.remaining >= 2 {
                v * 0.12
            } else {
                v * crate::js::pow(
                    if super::market::high(g, r.offer) {
                        0.48
                    } else {
                        0.67
                    },
                    r.remaining as f64,
                )
            }
        });
        let same = rs.iter().all(|r| {
            r.remaining > 0
                && lineup
                    .iter()
                    .any(|id| g.world[*id].name == g.world[r.offer].name)
        });
        let realistic = if same { 0. } else { now.max(0.) };
        let delay = (future - realistic).max(0.) * confidence * if hp < 43. { 0.36 } else { 0.58 };
        realistic + delay - rs.iter().map(|r| r.cost).sum::<f64>() * 0.9 - rs.len() as f64
    };
    let mut ranked: Vec<_> = routes.iter().map(|r| (*r, eval(&[*r]))).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut best = ranked.first().map_or(0., |r| r.1);
    let mut selected: Vec<_> = ranked.first().map(|r| r.0).into_iter().collect();
    let alternatives = &ranked[..ranked.len().min(6)];
    for (i, (a, _)) in alternatives.iter().enumerate() {
        for (b, _) in &alternatives[i + 1..] {
            if family(g.world[a.offer].name) != family(g.world[b.offer].name)
                && a.cost + b.cost <= spend
            {
                let v = eval(&[*a, *b]);
                if v > best {
                    best = v;
                    selected = vec![*a, *b]
                }
            }
        }
    }
    if best < 1. {
        selected.clear()
    }
    let mut result = Progression::default();
    for r in selected {
        let n = g.world[r.offer].name;
        result.purchases.push((n, r.count));
        result.protected.push(n)
    }
    let next_unit = next.iter().find(|id| !lineup.contains(id)).copied();
    let gain_level = next_score - current;
    let income = 5. + (cash / 10.).floor().min(5.);
    let next_cost = ((gap - 2.).max(0.) / 4.).ceil() * 4.;
    if next_unit.is_some()
        && projected > slots
        && hp >= 48.
        && gain_level >= 17.
        && can_level
        && (gap / 4.).ceil() * 4. > cash
        && next_cost <= cash + income
    {
        result.save = (next_cost - income).max(0.)
    }
    result.next = projected > slots && gain_level >= 15.;
    let mut invest = vec![];
    for (n, stock) in groups {
        if stock.len() < 2 || !stock.iter().any(|id| g.world[*id].position_y == 0) {
            continue;
        }
        if let Some((id, required)) = forecast(g, stock[0], &stock) {
            if required == stock.len() + 1 {
                let v = gain(g, plan, p, &next, next_score, projected, &[id]);
                if v >= 9. {
                    invest.push((n, v))
                }
            }
        }
    }
    invest.sort_by(|a, b| b.1.total_cmp(&a.1));
    result
        .protected
        .extend(invest.into_iter().take(2).map(|(n, _)| n));
    if let Some(id) = next_unit {
        result.protected.push(g.world[id].name)
    }
    Some(result)
}
