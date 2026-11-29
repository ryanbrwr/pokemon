//! Visible-shop upgrade and late-income forecasts in agent.ts and late-horizon.ts.
use super::{
    Plan, Policy,
    prep::improvement,
    scoring::{active, cap, family, score},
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
        precomputed, shop,
        utils::max_team_size,
    },
    js::exp,
    models::pokemon::Pid,
};
pub(super) fn high(g: &Game, id: Pid) -> bool {
    matches!(g.world[id].rarity, Rarity::EPIC | Rarity::ULTRA)
}
pub(super) fn enabled(g: &Game, s: Seat, p: &Policy) -> bool {
    let stage = g.state.stage_level;
    let level = g.world.players[s].level;
    (p.late_horizon == 1. && stage >= 16.)
        || (p.late_horizon == 2. && level >= 8. && stage >= 20.)
        || (p.late_horizon == 3. && level >= 7. && stage >= 18.)
}
fn upgrade(
    g: &mut Game,
    s: Seat,
    id: Pid,
    plan: &Plan,
    p: &Policy,
    strict: bool,
) -> Option<(f64, f64)> {
    let u = &g.world[id];
    if u.evolution_rule != "count" || !u.has_evolution() || u.evolution == Pkm::DEFAULT {
        return None;
    }
    let (n, evo) = (u.name, u.evolution);
    let next = create_pokemon_from_name(g, evo, Custom::None);
    let stock: Vec<_> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|&key| g.world[key].name == n && !g.world[key].items.has(Item::EVIOLITE))
        .collect();
    let need = data().units[&n].number_required? - stock.len() as f64;
    let field = active(g, s);
    if strict {
        let used: Vec<_> = stock
            .iter()
            .copied()
            .filter(|&key| g.world[key].position_y > 0)
            .collect();
        let order: Vec<_> = used
            .iter()
            .chain(stock.iter().filter(|&&key| g.world[key].position_y == 0))
            .copied()
            .collect();
        for key in order {
            for item in g.world[key].items.values() {
                if g.world[next].items.size() >= 3 || ITEM_COMPONENTS.contains(&item) {
                    continue;
                }
                g.world[next].items.add(item);
                if let Some(t) = synergy_given_by_item(item) {
                    g.world[next].types.add(t);
                }
            }
        }
        let value = if used.is_empty() {
            improvement(g, s, &[next], plan, p)
        } else {
            let after: Vec<_> = field
                .iter()
                .copied()
                .filter(|key| !used.contains(key))
                .chain([next])
                .collect();
            score(g, &after, plan, p) - score(g, &field, plan, p)
        };
        Some((need, value))
    } else {
        if let Some(&key) = stock
            .iter()
            .find(|&&key| g.world[key].position_y > 0 && !g.world[key].items.is_empty())
        {
            for i in g.world[key].items.values() {
                g.world[next].items.add(i);
            }
        }
        Some((need, improvement(g, s, &[next], plan, p)))
    }
}
pub(super) fn forecast_value(
    g: &mut Game,
    s: Seat,
    id: Pid,
    plan: &Plan,
    p: &Policy,
) -> Option<f64> {
    upgrade(g, s, id, plan, p, true).map(|v| v.1)
}
pub(super) fn pivot(g: &mut Game, s: Seat, id: Pid, plan: &Plan, p: &Policy) -> f64 {
    let current = improvement(g, s, &[id], plan, p);
    if !high(g, id) {
        return current;
    }
    let Some((needed, value)) = upgrade(g, s, id, plan, p, p.late_horizon >= 2.) else {
        return current;
    };
    let shortage = (needed - 1.).max(0.);
    current.max(
        value
            * (if shortage == 0. {
                0.90
            } else if shortage == 1. {
                0.52
            } else {
                0.26
            })
            - shortage * 1.8,
    )
}
#[derive(Clone, Copy)]
pub(super) struct Schedule {
    pub action: &'static str,
    pub reserve: f64,
    pub rolls: f64,
}
pub(super) fn horizon(
    g: &mut Game,
    s: Seat,
    plan: &Plan,
    p: &Policy,
    reserve: f64,
) -> Option<Schedule> {
    let stage = g.state.stage_level;
    let level = g.world.players[s].level;
    let field = active(g, s);
    let cash = g.world.players[s].money;
    let hp = g.world.players[s].life;
    let free = g.world.players[s].shop_free_rolls;
    let gap = game_data()
        .exp_table
        .get(&(level as i32))
        .copied()
        .unwrap_or(f64::INFINITY)
        - g.world.players[s].experience;
    let rule = g.state.special_game_rule;
    let can_level =
        experience::can_level_up(g, s) && max_team_size(level + 1., rule) > cap(g, s) as f64;
    let current = score(g, &field, plan, p);
    let owned = g.world.players[s].board.keys();
    let slot_gain = if can_level {
        owned
            .iter()
            .copied()
            .filter(|id| {
                g.world[*id].position_y == 0
                    && pokemon::can_be_placed(g, *id)
                    && pokemon::does_count_for_team_size(g, *id)
                    && !field
                        .iter()
                        .any(|f| family(g.world[*f].name) == family(g.world[*id].name))
            })
            .map(|id| {
                let mut team = field.clone();
                team.push(id);
                score(g, &team, plan, p) - current
            })
            .fold(0., f64::max)
    } else {
        0.
    };
    let weak = field
        .iter()
        .filter(|&&id| {
            g.world[id].stars == 1. && !high(g, id) && g.world[id].rarity != Rarity::LEGENDARY
        })
        .count();
    let mut unique: Vec<Pid> = vec![];
    for id in owned.iter().copied() {
        if let Some(key) = unique
            .iter_mut()
            .find(|k| g.world[**k].name == g.world[id].name)
        {
            *key = id
        } else {
            unique.push(id)
        }
    }
    let mut targets = vec![];
    for id in unique {
        if let Some((needed, v)) = upgrade(g, s, id, plan, p, p.late_horizon >= 2.) {
            if (1. ..=2.).contains(&needed) && v >= 3. {
                let n = g.world[id].name;
                targets.push((
                    g.world[id].rarity,
                    needed,
                    v,
                    shop::get_buy_price(g, n, rule),
                ))
            }
        }
    }
    if !(16. ..=29.).contains(&stage) || level < 6. || (field.len() as f64) < level - 1. {
        return None;
    }
    let losses = g.world.players[s]
        .history
        .iter()
        .rev()
        .take(3)
        .filter(|h| h.result == "DEFEAT")
        .count();
    let inv = &g.world.players[s].items;
    let coins = inv.iter().filter(|&&i| i == Item::GIMMIGHOUL_COIN).count() as f64;
    let amulets = (inv.iter().filter(|&&i| i == Item::AMULET_COIN).count()
        + owned
            .iter()
            .filter(|id| g.world[**id].items.has(Item::AMULET_COIN))
            .count()) as f64;
    let red = inv.iter().filter(|&&i| i == Item::RED_SCALE).count() as f64;
    let rarities = [
        Rarity::COMMON,
        Rarity::UNCOMMON,
        Rarity::RARE,
        Rarity::EPIC,
        Rarity::ULTRA,
    ];
    let pops = rarities.map(|r| {
        let units = precomputed::pokemons_per_rarity(g, r);
        precomputed::get_regulars_tier1(g, &units).len().max(1) as f64
    });
    let market_need = (weak as f64 * 2.
        + f64::from(field.iter().filter(|&&id| high(g, id)).count() < 2) * 3.)
        .min(10.);
    let expected = |level: f64, rolls: f64, cash: f64| {
        if rolls <= 0. || cash <= 0. {
            return 0.;
        }
        let rates = &game_data().rarity_probability_per_level[&(level.min(9.) as i32)];
        let mut gains: Vec<_> = targets
            .iter()
            .filter_map(|(r, need, value, price)| {
                let i = rarities.iter().position(|v| v == r)?;
                if price * need > cash {
                    return None;
                }
                let mean = rolls * 6. * rates[i] / pops[i];
                let hit = if *need <= 1. {
                    1. - exp(-mean)
                } else {
                    1. - exp(-mean) * (1. + mean)
                };
                Some(hit * value)
            })
            .collect();
        gains.sort_by(|a, b| b.total_cmp(a));
        let hi = rates[3] + 1.5 * rates[4];
        gains.first().unwrap_or(&0.)
            + gains.get(1).unwrap_or(&0.) * 0.6
            + market_need * (1. - exp(-rolls * hi * 0.31)) * (cash / 9.).min(1.)
    };
    let damage = (stage / 2.).ceil() + (field.len() as f64 - 2.).max(4.);
    let danger = hp <= damage * if losses >= 2 { 2. } else { 1. } + 4.;
    let reserve = if danger {
        0.
    } else {
        reserve
            .min(if stage >= 23. { 16. } else { 30. })
            .min((cash - 5.).max(0.))
    };
    let spend = (cash - reserve).max(0.);
    let budget = if stage >= 19. {
        p.late_rolls
    } else {
        p.mid_rolls
    };
    let now = budget.max(1.).min((spend - 7.).max(0.) + free);
    let burn = expected(level, now, spend) - (now - free).max(0.) * 0.13;
    let mut champion = Schedule {
        action: "roll",
        reserve,
        rolls: now,
    };
    let mut value = burn + if danger { 3.5 } else { 0. };
    if can_level {
        let slot_value = slot_gain * 0.69 + if level == 7. && stage <= 20. { 2.5 } else { 0. };
        let mut bank = cash;
        let mut income = 0.;
        for wait in 0..=if danger {
            0
        } else if losses >= 2 {
            1
        } else {
            2
        } {
            let cost = ((gap - 2. * wait as f64).max(0.) / 4.).ceil() * 4.;
            let left = bank - cost;
            if left >= 0. {
                let after = budget.min((left - 7.).max(0.) + if wait == 0 { free } else { 0. });
                let quality = slot_value * [1., 0.73, 0.52][wait]
                    + expected(level + 1., after, left) * [1., 0.85, 0.72][wait]
                    - 0.105 * cost
                    - wait as f64 * (losses as f64 * 1.8 + damage / hp.max(1.) * 6.);
                if quality > value + 0.8 {
                    value = quality;
                    champion = if wait == 0 {
                        Schedule {
                            action: "level",
                            reserve: reserve.min((left - 5.).max(0.)),
                            rolls: after,
                        }
                    } else {
                        Schedule {
                            action: "bank",
                            reserve: reserve.max(cost - income + 4.),
                            rolls: free,
                        }
                    }
                }
            }
            let change = 5.
                + red * 5.
                + if rule == Some(SpecialGameRule::BLOOD_MONEY) {
                    0.
                } else {
                    (5. + coins - amulets).min((bank / 10.).floor()).max(0.)
                };
            bank += change;
            income += change
        }
    }
    if champion.action == "roll" && !danger && (now == 0. || burn < 2.1) {
        None
    } else {
        Some(champion)
    }
}
