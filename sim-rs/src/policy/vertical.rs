use super::{Plan, VerticalTarget, scoring::*};
use crate::{
    data::{data, synergy_thresholds},
    enums::*,
    game::{Game, Seat, data::game_data, pokemon},
};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
const TIERS: [Rarity; 5] = [
    Rarity::COMMON,
    Rarity::UNCOMMON,
    Rarity::RARE,
    Rarity::EPIC,
    Rarity::ULTRA,
];
static CATALOG: LazyLock<(Vec<(Pkm, usize)>, [usize; 5])> = LazyLock::new(|| {
    let mut choices = vec![];
    let mut counts = [0; 5];
    for (tier, rarity) in TIERS.into_iter().enumerate() {
        for name in Pkm::ALL {
            if name == Pkm::DEFAULT {
                continue;
            }
            let Some(u) = data().units.get(&name) else {
                continue;
            };
            if u.stars != 1. || u.rarity != rarity {
                continue;
            }
            choices.push((name, tier));
            if !u.additional && !u.regional {
                counts[tier] += 1;
            }
        }
    }
    (choices, counts)
});
pub fn apply_vertical_plan(g: &mut Game, seat: Seat, plan: &Plan) -> Plan {
    apply_vertical_plan_with(g, seat, plan, None)
}
pub fn apply_vertical_plan_with(g: &mut Game, seat: Seat, plan: &Plan, pol: Option<&super::Policy>) -> Plan {
    let stage = g.state.stage_level;
    if !(8. ..=29.).contains(&stage) {
        return plan.clone();
    }
    let p = &g.world.players[seat];
    let owned: Vec<_> = p
        .board
        .keys()
        .into_iter()
        .filter(|id| pokemon::can_be_placed(g, *id) && pokemon::does_count_for_team_size(g, *id))
        .collect();
    let field: Vec<_> = owned
        .iter()
        .copied()
        .filter(|id| g.world[*id].position_y > 0)
        .collect();
    if field.len() < 4 {
        return plan.clone();
    }
    let mut overlap = HashMap::new();
    for idx in 0..g.seats() {
        if idx == seat || !g.state.players[idx].alive {
            continue;
        }
        for id in g.world.players[idx].board.keys() {
            if g.world[id].position_y > 0 {
                *overlap.entry(family(g.world[id].name)).or_insert(0) += 1;
            }
        }
    }
    let cap = (cap(g, seat) + if stage <= 17. { 2 } else { 1 }).min(9) as f64;
    let rates = &game_data().rarity_probability_per_level
        [&((p.level + f64::from(stage < 21.)).min(9.) as i32)];
    let mut best = None;
    let mut value = f64::NEG_INFINITY;
    for t in p.synergies.keys() {
        let current = p.synergy(t);
        if current < 2. {
            continue;
        }
        let typed: Vec<_> = field
            .iter()
            .copied()
            .filter(|id| g.world[*id].types.has(t))
            .collect();
        if typed.is_empty() {
            continue;
        }
        let fam: HashSet<_> = typed.iter().map(|id| family(g.world[*id].name)).collect();
        let bonus = (current - fam.len() as f64).max(0.);
        let mut bench: Vec<_> = owned
            .iter()
            .copied()
            .filter(|id| {
                g.world[*id].position_y == 0
                    && g.world[*id].types.has(t)
                    && !fam.contains(&family(g.world[*id].name))
            })
            .collect();
        bench.sort_by(|a, b| g.world[*a].stars.total_cmp(&g.world[*b].stars));
        let mut bench_fam = Vec::new();
        for id in bench {
            let f = family(g.world[id].name);
            if !bench_fam.contains(&f) {
                bench_fam.push(f)
            }
        }
        let mut options: Vec<(Pkm, Pkm, f64, f64)> = vec![];
        for &(name, tier) in &CATALOG.0 {
            let u = &data().units[&name];
            if !u.types.contains(&t)
                || (u.additional || u.regional)
                    && !g.state.additional_pokemons.contains(&name)
                    && !p.regional_pokemons.contains(&name)
            {
                continue;
            }
            let key = family(name);
            if fam.contains(&key) || bench_fam.contains(&key) {
                continue;
            }
            let mean = (if stage < 17. { 6. } else { 4. }) * 6. * rates[tier]
                / CATALOG.1[tier].max(1) as f64
                / (1. + *overlap.get(&key).unwrap_or(&0) as f64 * 0.35);
            let chance = if g.state.players[seat].shop.contains(&name) {
                1.
            } else {
                1. - crate::js::exp(-mean)
            };
            if chance < 0.045 {
                continue;
            }
            let quality = chance * (1. + u.hp / 240. + tier as f64 * 0.15)
                + if owned.iter().any(|id| family(g.world[*id].name) == key) {
                    0.3
                } else {
                    0.
                };
            if let Some(i) = options.iter_mut().find(|o| o.0 == key) {
                if i.3 < quality {
                    *i = (key, name, chance, quality)
                }
            } else {
                options.push((key, name, chance, quality))
            }
        }
        options.sort_by(|a, b| b.3.total_cmp(&a.3));
        let shops = options
            .iter()
            .filter(|o| g.state.players[seat].shop.contains(&o.1))
            .count();
        let core = typed.iter().fold(0., |s, id| {
            s + if g.world[*id].stars >= 2. { 0.9 } else { 0. }
                + g.world[*id].items.len() as f64 * 0.48
        });
        let tiers = synergy_thresholds(t);
        let highest = tiers
            .iter()
            .copied()
            .filter(|v| *v <= current)
            .last()
            .unwrap_or(0.);
        for (idx, &depth) in tiers.iter().enumerate() {
            if depth < 4. || depth < highest || depth > cap + bonus || depth - current > 3. {
                continue;
            }
            let missing =
                (depth - current - bench_fam.len() as f64 - shops as f64).max(0.) as usize;
            let projected: Vec<_> = options.iter().filter(|o| o.2 < 1.).collect();
            let budget = (if p.life >= 50. { 1.45 } else { 0.75 }) + (p.money / 100.).min(0.55);
            if missing as f64 > budget.ceil() || missing > projected.len() {
                continue;
            }
            let cost = projected
                .iter()
                .take(missing)
                .map(|o| 1. - o.2)
                .sum::<f64>();
            let val = (idx + 1) as f64 * 2.5 + core.min(8.) + current * 0.5
                - (depth - current).max(0.) * 0.8
                - cost * 3.
                + if plan.traits.iter().any(|n| n == t.as_str()) {
                    0.55
                } else {
                    0.
                }
                + if g.state.players[seat].policy_vertical_goal == Some(t) {
                    1.5
                } else {
                    0.
                };
            let val = val + pol.map_or(0., |p| 4. * trait_weight(p, t));
            if val <= value {
                continue;
            }
            value = val;
            let mut result = plan.clone();
            result.traits = vec![t.as_str().into()];
            if let Some(s) = plan.traits.iter().find(|n| {
                n.as_str() != t.as_str()
                    && Synergy::parse(n)
                        .is_some_and(|t| typed.iter().any(|id| g.world[*id].types.has(t)))
            }) {
                result.traits.push(s.clone());
            }
            let mut priority = vec![];
            for name in options.iter().map(|o| o.1).chain(bench_fam.iter().copied()) {
                if !priority.contains(&name) {
                    priority.push(name)
                }
            }
            result.shop_priorities = priority
                .into_iter()
                .take(4)
                .map(|n| n.as_str().into())
                .collect();
            result.vertical_target = Some(VerticalTarget {
                trait_name: t.as_str().into(),
                tier: depth,
            });
            best = Some((t, result));
        }
    }
    if let Some((t, result)) = best {
        g.state.players[seat].policy_vertical_goal = Some(t);
        result
    } else {
        plan.clone()
    }
}
