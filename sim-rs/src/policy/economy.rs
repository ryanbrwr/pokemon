//! Matched fight and shop samples used by the two economy search policies.
use super::{
    late_combat::{fight, opponents},
    preparation::{Action, Prep, Scenario},
    scoring::{active, cap, family},
    tactics::{capture_side, stat},
};
use crate::{
    data::synergy_thresholds,
    enums::*,
    game::{Game, Seat, data::game_data, models::experience, pokemon, pve, shop, utils},
    models::player::{Side, Unit},
};
use std::collections::HashSet;
#[derive(Debug, Clone, Copy)]
pub(super) enum Decision {
    Hold,
    Level,
    Roll(i32),
    Shop(usize, Pkm),
}
pub(super) fn compare(
    g: &Game,
    s: Seat,
    buying: bool,
    pairs: &HashSet<Pkm>,
) -> Option<&'static str> {
    let stage = g.state.stage_level;
    let p = &g.world.players[s];
    let level = p.level;
    let buy = ((game_data()
        .exp_table
        .get(&(level as i32))
        .copied()
        .unwrap_or(f64::INFINITY)
        - p.experience)
        / 4.)
        .ceil();
    let rule = g.state.special_game_rule;
    let can_level = experience::can_level_up(g, s)
        && (1. ..=2.).contains(&buy)
        && p.money >= buy * experience::get_level_up_cost(rule) + 2.
        && active(g, s).len() == cap(g, s);
    let mut enters: Vec<_> = p
        .board
        .keys()
        .into_iter()
        .filter(|id| {
            g.world[*id].position_y == 0
                && pokemon::can_be_placed(g, *id)
                && pokemon::does_count_for_team_size(g, *id)
        })
        .collect();
    enters.sort_by(|a, b| {
        let a = &g.world[*a];
        let b = &g.world[*b];
        let diff = (b.max_hp - a.max_hp) / 24. + b.stars * 4. - a.stars * 4.;
        diff.total_cmp(&0.)
    });
    let incoming = can_level.then(|| enters.first().copied()).flatten();
    if !(10. ..=25.).contains(&stage)
        || p.money < 8.
        || incoming.is_none() && (!buying || pairs.is_empty())
    {
        return None;
    }
    let threats = opponents(g, s, 4);
    if threats.len() < 2 {
        return None;
    }
    let base = capture_side(g, s);
    let seed = stage * 977.;
    let evaluate = |side: &Side| {
        Some(
            (fight(side, &threats[0], stage, rule, seed, false)?.0
                + fight(side, &threats[1], stage, rule, seed + 1., true)?.0)
                / 2.,
        )
    };
    let before = evaluate(&base)?;
    let mut xp = 0.;
    if let Some(id) = incoming {
        let u = &g.world[id];
        let row = if u.range <= 1. { 3. } else { 1. };
        if let Some(x) = [3., 4., 2., 5., 1., 6., 0., 7.]
            .into_iter()
            .find(|x| !base.units.iter().any(|u| u.x == *x && u.y == row))
        {
            let mut next = base.clone();
            next.level = Some(level + 1.);
            let target = next.units.iter_mut().find(|v| v.id == u.id)?;
            target.x = x;
            target.y = row;
            xp = evaluate(&next)? - before
        }
    }
    let scenario = Scenario::new(g, s, threats[0].clone());
    let mut roll = 0.;
    if !pairs.is_empty() {
        for offset in [201., 581., 931.] {
            let seed = (seed + offset) as u32;
            let sample = scenario.prepare(seed, &[Action::Roll])?;
            if let Some(&(idx, _, _, _)) = sample
                .shop
                .iter()
                .find(|(_, n, c, _)| pairs.contains(n) && *c <= sample.gold)
            {
                let next = scenario.prepare(seed, &[Action::Roll, Action::Buy(idx)])?;
                roll += (evaluate(&next.board)? - before) / 3.
            }
        }
    }
    if xp >= 4. && xp >= roll + 3. {
        Some("level")
    } else if roll >= 4. && roll >= xp + 3. {
        Some("roll")
    } else {
        None
    }
}
fn can_field(u: &Unit) -> bool {
    u.name != "EGG"
        && u.passive.as_deref() != Some("INANIMATE")
        && !u.items.iter().any(|i| i == "GOLD_BOW")
}
fn board_power(lineup: &[&Unit]) -> f64 {
    let mut seen = HashSet::new();
    let mut counts = crate::js::OrderedMap::new();
    let mut score = 0.;
    let mut melee = 0;
    for u in lineup {
        score += stat(u, "maxHP", 100.) / 37.
            + (stat(u, "def", 0.) + stat(u, "speDef", 0.)) / 5.
            + stat(u, "atk", 5.) / 3.
            + u.stars.unwrap_or(1.) * 4.
            + u.items.len() as f64 * 2.4;
        melee += usize::from(stat(u, "range", 1.) <= 1.);
        let f = family(Pkm::parse(&u.name).unwrap());
        for t in u.types.iter().flatten().filter_map(|k| Synergy::parse(k)) {
            if seen.insert((f, t)) {
                counts.set(t, counts.get(t).unwrap_or(0.) + 1.)
            }
        }
    }
    for t in counts.keys() {
        let n = counts.get(t).unwrap();
        score += synergy_thresholds(t).iter().filter(|v| **v <= n).count() as f64 * 5. + n * 0.18
    }
    if melee == 0 || melee == lineup.len() {
        score -= 3.
    }
    score
}
fn deployed(side: &Side, slots: usize, limit: usize) -> Vec<(Side, f64)> {
    let mut lineup: Vec<_> = side
        .units
        .iter()
        .filter(|u| u.y > 0. && can_field(u))
        .collect();
    let bench: Vec<_> = side
        .units
        .iter()
        .filter(|u| u.y == 0. && can_field(u))
        .collect();
    let options = |units: &Vec<&Unit>, swap: bool| {
        let mut out = vec![];
        for &b in &bench {
            if units.iter().any(|u| u.id == b.id) {
                continue;
            }
            if units.len() < slots {
                let team: Vec<_> = units
                    .iter()
                    .map(|u| u.id.clone())
                    .chain([b.id.clone()])
                    .collect();
                out.push(team)
            } else if swap {
                for i in 0..units.len() {
                    let mut team: Vec<_> = units.iter().map(|u| u.id.clone()).collect();
                    team[i] = b.id.clone();
                    out.push(team)
                }
            }
        }
        out
    };
    let resolve = |ids: &Vec<String>| {
        ids.iter()
            .map(|id| side.units.iter().find(|u| &u.id == id).unwrap())
            .collect::<Vec<_>>()
    };
    while lineup.len() + 1 < slots {
        let mut additions: Vec<_> = options(&lineup, false)
            .iter()
            .map(resolve)
            .map(|team| (board_power(&team), team))
            .collect();
        additions.sort_by(|a, b| b.0.total_cmp(&a.0));
        if let Some((_, team)) = additions.into_iter().next() {
            lineup = team
        } else {
            break;
        }
    }
    let mut candidates = vec![(board_power(&lineup), lineup.clone())];
    candidates.extend(
        options(&lineup, true)
            .iter()
            .map(resolve)
            .map(|team| (board_power(&team), team)),
    );
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![];
    for (power, team) in candidates.into_iter().take(limit) {
        let mut field: Vec<Unit> = side
            .units
            .iter()
            .filter(|u| u.y > 0. && !can_field(u))
            .cloned()
            .collect();
        let mut occupied: HashSet<_> = field
            .iter()
            .chain(team.iter().filter(|u| u.y > 0.).copied())
            .map(|u| (u.x as i32, u.y as i32))
            .collect();
        for u in team {
            let mut u = u.clone();
            if u.y == 0. {
                let rows = if stat(&u, "range", 1.) <= 1. {
                    [3, 2, 1]
                } else {
                    [1, 2, 3]
                };
                let Some((x, y)) = rows
                    .into_iter()
                    .flat_map(|y| [3, 4, 2, 5, 1, 6, 0, 7].map(|x| (x, y)))
                    .find(|pos| !occupied.contains(pos))
                else {
                    return vec![];
                };
                occupied.insert((x, y));
                u.x = x as f64;
                u.y = y as f64
            }
            field.push(u)
        }
        let remaining: Vec<_> = side
            .units
            .iter()
            .filter(|u| !field.iter().any(|f| f.id == u.id))
            .enumerate()
            .map(|(x, u)| {
                let mut clone = u.clone();
                clone.x = x as f64;
                clone.y = 0.;
                clone
            })
            .collect();
        field.extend(remaining);
        let mut board = side.clone();
        board.units = field;
        out.push((board, power))
    }
    out
}
fn purchase(
    state: &Prep,
    scenario: &Scenario,
    rolls: usize,
    seed: u32,
    bank: f64,
    power: f64,
    pairs: &HashSet<Pkm>,
) -> Option<(usize, Pkm, Side, f64)> {
    let mut options: Vec<_> = state
        .shop
        .iter()
        .copied()
        .filter(|(_, n, c, legal)| *legal && *n != Pkm::DEFAULT && state.gold - c >= bank)
        .collect();
    options.sort_by(|a, b| {
        pairs
            .contains(&b.1)
            .cmp(&pairs.contains(&a.1))
            .then_with(|| b.2.total_cmp(&a.2))
    });
    let mut best = None;
    for (idx, n, _, _) in options.into_iter().take(3) {
        let actions: Vec<_> = (0..rolls)
            .map(|_| Action::Roll)
            .chain([Action::Buy(idx)])
            .collect();
        if let Some(after) = scenario.prepare(seed, &actions) {
            if let Some((board, v)) = deployed(&after.board, after.capacity, 1).into_iter().next() {
                if v >= power + 0.7 && best.as_ref().is_none_or(|(_, _, _, _, b)| v > *b) {
                    best = Some((idx, n, board, after.gold, v))
                }
            }
        }
    }
    best.map(|(idx, n, board, gold, _)| (idx, n, board, gold))
}
pub(super) fn search(
    g: &mut Game,
    s: Seat,
    reserve: f64,
    budget: f64,
    pairs: &HashSet<Pkm>,
) -> Option<Decision> {
    let stage = g.state.stage_level;
    let rule = g.state.special_game_rule;
    let p = &g.world.players[s];
    let level = p.level;
    let buy = ((game_data()
        .exp_table
        .get(&(level as i32))
        .copied()
        .unwrap_or(f64::INFINITY)
        - p.experience)
        / 4.)
        .ceil();
    let cash = p.money;
    let cost = experience::get_level_up_cost(rule);
    let slots = cap(g, s);
    let next_slots = utils::max_team_size(level + 1., rule) as usize;
    let life = p.life;
    let close = life <= (stage / 2.).ceil() + 10.;
    let free = p.shop_free_rolls;
    let can_level = experience::can_level_up(g, s)
        && buy > 0.
        && buy <= 8.
        && next_slots > slots
        && cash >= buy * cost
        && active(g, s).len() == slots
        && p.board.keys().into_iter().any(|id| {
            g.world[id].position_y == 0
                && pokemon::can_be_placed(g, id)
                && pokemon::does_count_for_team_size(g, id)
        });
    let rolls = budget.floor().min(4.).min(free + cash).max(0.) as i32;
    if stage < 12.
        || pve::pve_stage(g, stage).is_some()
        || cash < 4.
        || active(g, s).len() < 4
        || !can_level && (rolls == 0 || !close && pairs.is_empty())
    {
        return None;
    }
    let mut threats = opponents(g, s, 3);
    for side in &mut threats {
        side.items.clear();
        side.units.retain(|u| u.y > 0.)
    }
    let mut combined = threats.first()?.clone();
    combined.units = threats
        .iter()
        .flat_map(|side| side.units.iter().cloned())
        .collect();
    let scenario = Scenario::new(g, s, combined);
    let base = capture_side(g, s);
    let seed = format!(
        "{}:{}",
        g.world.players[s].id,
        crate::js::json_number(stage)
    )
    .bytes()
    .fold(2166136261u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(16777619)
    });
    let gold_floor = if close { 0. } else { cash.min(reserve).max(0.) };
    let evaluate = |board: &Side| {
        let mut values = vec![];
        for (i, enemy) in threats.iter().take(2).enumerate() {
            for red in [false, true] {
                values.push(
                    fight(
                        board,
                        enemy,
                        stage,
                        rule,
                        (seed ^ (0x96c4b99b + i as u32 * 401)) as f64,
                        red,
                    )?
                    .0,
                )
            }
        }
        Some(values)
    };
    let (initial, power) = deployed(&base, slots, 1).into_iter().next()?;
    let before = evaluate(&initial)?;
    let utility = |v: f64| {
        v - if v <= -life { 22. } else { 0. } - if v < 0. && life + v <= 8. { 3. } else { 0. }
    };
    let mut results = vec![];
    let mut compare = |choice: Decision, trials: Vec<(Option<Side>, f64)>| -> Option<()> {
        let mut gain = 0.;
        let mut penalty = 0.;
        let mut saves = 0;
        let n = trials.len() as f64;
        for (board, gold) in trials {
            let after = if let Some(board) = board {
                evaluate(&board)?
            } else {
                before.clone()
            };
            for (&a, &b) in after.iter().zip(&before) {
                gain += utility(a) - utility(b);
                saves += i32::from(a > -life && b <= -life) - i32::from(a <= -life && b > -life)
            }
            penalty += (if close {
                0.1
            } else if matches!(choice, Decision::Level) {
                0.22
            } else {
                0.38
            }) * (cash - gold)
                + if close || rule == Some(SpecialGameRule::BLOOD_MONEY) {
                    0.
                } else {
                    1.35 * ((cash / 10.).floor().min(5.) - (gold / 10.).floor().min(5.))
                }
        }
        gain /= n * before.len() as f64;
        results.push((choice, gain - penalty / n, gain, saves));
        Some(())
    };
    if can_level && cash - buy * cost >= if close { 0. } else { gold_floor.min(3.) } {
        let mut lifted = base.clone();
        lifted.level = Some(level + 1.);
        for (board, _) in deployed(&lifted, next_slots, 2) {
            compare(Decision::Level, vec![(Some(board), cash - buy * cost)])?
        }
    }
    if g.state.players[s]
        .shop
        .iter()
        .any(|&n| n != Pkm::DEFAULT && cash - shop::get_buy_price(g, n, rule) >= gold_floor)
    {
        let prep = scenario.prepare(seed, &[])?;
        if let Some((idx, n, board, gold)) =
            purchase(&prep, &scenario, 0, seed, gold_floor, power, pairs)
        {
            compare(Decision::Shop(idx, n), vec![(Some(board), gold)])?
        }
    }
    if rolls > 0 && (close || !pairs.is_empty()) && (cash - gold_floor >= 3. || free > 0.) {
        let mut trials = vec![];
        for path in 0..4 {
            let seed = seed ^ (0x18f7b9 + path * 25931);
            let mut gold = cash;
            let mut free = free;
            let mut result = None;
            for n in 1..=rolls as usize {
                if free <= 0. && gold - gold_floor <= 1. {
                    break;
                }
                let actions: Vec<_> = (0..n).map(|_| Action::Roll).collect();
                let prep = scenario.prepare(seed, &actions)?;
                gold = prep.gold;
                free = prep.free;
                if let Some((_, _, board, cash)) =
                    purchase(&prep, &scenario, n, seed, gold_floor, power, pairs)
                {
                    result = Some(board);
                    gold = cash;
                    break;
                }
            }
            trials.push((result, gold))
        }
        if trials.iter().any(|(b, _)| b.is_some()) {
            compare(Decision::Roll(rolls), trials)?
        }
    }
    results.sort_by(|a, b| b.1.total_cmp(&a.1));
    if let Some(&(choice, v, gain, saves)) = results.first() {
        if v >= 2. && gain >= 3. && saves >= 0 {
            return Some(choice);
        }
    }
    let safe = before.iter().all(|v| *v >= 0.)
        || !close && before.iter().filter(|v| **v > 0.).count() * 2 > before.len();
    (safe && !close && (can_level || !results.is_empty())).then_some(Decision::Hold)
}
