//! Generate, validate and apply lineup proposals for the live training room.
use super::{
    OpponentForecast,
    scoring::{benchable, equip, move_unit},
    tactics::{apply_move, pid, stat},
};
use crate::{
    data::{data, synergy_thresholds},
    enums::*,
    game::{Game, Seat, data::game_data, enums::GamePhaseState, pokemon, pve},
    lineup,
    models::{
        player::{Side, Unit, get_pokemon_at},
        pokemon::Pid,
        synergies::compute_synergies_rule,
    },
};
#[derive(Clone)]
struct Swap {
    enter: String,
    leave: String,
    x: f64,
    y: f64,
    reclaim: Vec<Item>,
}
#[derive(Clone)]
struct Layout {
    board: Side,
    swaps: Vec<Swap>,
    positions: Vec<(String, f64, f64)>,
    estimate: f64,
}
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineupProposal {
    pub initial_gain: f64,
    pub confirmation_gain: f64,
    pub swap_count: usize,
    pub position_change_count: usize,
    pub forecast_coverage: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formation: Option<[f64; 5]>,
}
pub struct LineupPlan {
    pub proposals: Vec<LineupProposal>,
    layouts: Vec<Layout>,
}
fn strength(u: &Unit) -> f64 {
    stat(u, "maxHP", 0.) / 29.
        + u.stars.unwrap_or(1.) * 4.
        + stat(u, "atk", 0.) / 3.2
        + (stat(u, "def", 0.) + stat(u, "speDef", 0.)) / 8.
        + u.items.len() as f64 * 4.
}
fn ranged(u: &Unit) -> bool {
    stat(u, "range", 1.) > 1.
}
pub(super) fn ordinary(g: &Game, id: Pid) -> bool {
    let u = &g.world[id];
    !matches!(
        u.name,
        Pkm::DITTO | Pkm::MELTAN | Pkm::MANTYKE | Pkm::REMORAID
    ) && u.evolution_rule != "placement"
        && !data()
            .passive_effects
            .get(&u.passive)
            .is_some_and(|entries| {
                entries.iter().any(|e| {
                    matches!(
                        e.base.as_str(),
                        "OnChangePositionEffect" | "OnSpotlightChangeEffect"
                    )
                })
            })
}
fn reclaim(g: &Game, incoming: Pid, outgoing: Pid) -> Option<Vec<Item>> {
    let (a, b) = (&g.world[incoming], &g.world[outgoing]);
    if b.tm != Ability::DEFAULT {
        return None;
    }
    let held = b.items.values();
    if held.is_empty() {
        return Some(held);
    }
    if !a.can_hold_items
        || a.items.size() + held.len() > 3
        || a.evolution_rule == "item"
        || data()
            .passive_effects
            .get(&a.passive)
            .is_some_and(|entries| entries.iter().any(|e| e.base == "OnItemDroppedEffect"))
    {
        return None;
    }
    let removable = game_data()
        .config("RemovableItems")
        .unwrap()
        .as_array()
        .unwrap();
    held.iter()
        .all(|i| {
            (removable.iter().any(|val| val.as_str() == Some(i.as_str()))
                || g.state.special_game_rule == Some(SpecialGameRule::SLAMINGO)
                    && *i != Item::RARE_CANDY)
                && !a.items.has(*i)
                && !ITEM_COMPONENTS.contains(i)
                && !SCARVES.contains(i)
                && synergy_given_by_item(*i).is_none()
                && !UNHOLDABLE_ITEMS.contains(i)
                && !data()
                    .item_effects
                    .get(i)
                    .is_some_and(|entries| entries.iter().any(|e| e.base == "OnItemDroppedEffect"))
        })
        .then_some(held)
}
pub(super) fn projected_counts(
    g: &mut Game,
    s: Seat,
    board: &Side,
) -> crate::js::OrderedMap<Synergy, f64> {
    let original = g.world.pokemons.len();
    let mut ids = vec![];
    for u in board.units.iter().filter(|u| u.y > 0.) {
        let mut copy = g.world[pid(g, s, u).unwrap()].clone();
        copy.position_y = u.y as i32;
        copy.items.clear();
        for i in &u.items {
            copy.items.add(Item::parse(i).unwrap());
        }
        ids.push(Pid(g.world.pokemons.len() as u32));
        g.world.pokemons.push(copy)
    }
    let bonuses = g.world.players[s].bonus_synergies.clone();
    let counts = compute_synergies_rule(&mut g.world, &ids, &bonuses, g.state.special_game_rule);
    g.world.pokemons.truncate(original);
    counts
}
fn traits(g: &mut Game, s: Seat, board: &Side) -> (f64, Vec<usize>) {
    let counts = projected_counts(g, s, board);
    let mut value = 0.;
    let mut equipment = vec![];
    for t in counts.keys() {
        let levels = synergy_thresholds(t)
            .iter()
            .filter(|&&threshold| counts.get(t).unwrap() >= threshold)
            .count();
        if levels > 0 {
            value +=
                levels as f64 * if t == Synergy::BABY { 1. } else { 3.7 } + (levels - 1) as f64 * 2.
        }
        if matches!(t, Synergy::ARTIFICIAL | Synergy::NORMAL) {
            equipment.push(levels)
        }
    }
    (value, equipment)
}
fn plan(g: &mut Game, s: Seat, base: &Side, swaps: &[Swap], equipment: &[usize]) -> Option<Layout> {
    let mut board = base.clone();
    for (i, swap) in swaps.iter().enumerate() {
        board = apply_move(&board, &swap.enter, swap.x, swap.y);
        if i + 1 < swaps.len() && traits(g, s, &board).1 != equipment {
            return None;
        }
    }
    for sw in swaps {
        if !sw.reclaim.is_empty() {
            for u in &mut board.units {
                if u.id == sw.leave {
                    u.items.clear()
                }
                if u.id == sw.enter {
                    u.items
                        .extend(sw.reclaim.iter().map(|i| i.as_str().to_owned()))
                }
            }
        }
    }
    for sw in swaps {
        let e = board.units.iter().find(|u| u.id == sw.enter).unwrap();
        let row = if ranged(e) { 1. } else { 3. };
        if e.y != row {
            let nearest = (0..8)
                .filter(|&x| !board.units.iter().any(|u| u.x == x as f64 && u.y == row))
                .min_by(|a, b| (*a as f64 - e.x).abs().total_cmp(&(*b as f64 - e.x).abs()));
            if let Some(x) = nearest {
                board = apply_move(&board, &sw.enter, x as f64, row)
            }
        }
    }
    let (value, eq) = traits(g, s, &board);
    if eq != equipment {
        return None;
    }
    let field: Vec<_> = board.units.iter().filter(|u| u.y > 0.).collect();
    let tanks = field.iter().filter(|u| !ranged(u)).count();
    let balance =
        -((2usize.saturating_sub(tanks) + 2usize.saturating_sub(field.len() - tanks)) as f64) * 3.;
    let estimate = field.iter().map(|u| strength(u)).sum::<f64>() + value + balance;
    let positions = swaps
        .iter()
        .map(|sw| {
            let u = board.units.iter().find(|u| u.id == sw.enter).unwrap();
            (u.id.clone(), u.x, u.y)
        })
        .collect();
    Some(Layout {
        board,
        swaps: swaps.to_vec(),
        positions,
        estimate,
    })
}
fn variants(g: &Game, s: Seat, layout: &Layout) -> Vec<Layout> {
    let board = &layout.board;
    let field: Vec<_> = board.units.iter().filter(|u| u.y > 0.).collect();
    let fixed: Vec<_> = field
        .iter()
        .filter(|u| {
            pid(g, s, u).is_none_or(|id| {
                !pokemon::can_be_placed(g, id) || !benchable(g, id) || !ordinary(g, id)
            })
        })
        .map(|u| u.id.as_str())
        .collect();
    let mut boards = vec![];
    if fixed.is_empty() {
        let min = field.iter().map(|u| u.x).fold(f64::INFINITY, f64::min);
        let max = field.iter().map(|u| u.x).fold(f64::NEG_INFINITY, f64::max);
        for offset in [-min, 7. - max, -1., 1.] {
            if offset != 0. && min + offset >= 0. && max + offset <= 7. {
                let mut new = board.clone();
                for u in &mut new.units {
                    if u.y > 0. {
                        u.x += offset
                    }
                }
                boards.push(new)
            }
        }
        let mut new = board.clone();
        for u in &mut new.units {
            if u.y > 0. {
                u.x = 7. - u.x
            }
        }
        boards.push(new)
    }
    let mut carries: Vec<_> = field
        .iter()
        .copied()
        .filter(|u| ranged(u) && !fixed.contains(&u.id.as_str()))
        .collect();
    carries.sort_by(|a, b| {
        b.items
            .len()
            .cmp(&a.items.len())
            .then_with(|| strength(b).total_cmp(&strength(a)))
    });
    if let Some(c) = carries.first() {
        for x in [0., 3., 4., 7.] {
            if !field
                .iter()
                .find(|u| u.x == x && u.y == 1.)
                .is_some_and(|u| u.id == c.id || fixed.contains(&u.id.as_str()))
            {
                boards.push(apply_move(board, &c.id, x, 1.))
            }
        }
    }
    boards
        .into_iter()
        .map(|board| {
            let positions = board
                .units
                .iter()
                .filter(|u| u.y > 0. && !fixed.contains(&u.id.as_str()))
                .map(|u| (u.id.clone(), u.x, u.y))
                .collect();
            Layout {
                positions,
                board,
                ..layout.clone()
            }
        })
        .collect()
}
fn signature(board: &Side) -> String {
    let mut field: Vec<_> = board.units.iter().filter(|u| u.y > 0.).cloned().collect();
    field.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    for u in &mut field {
        u.id.clear()
    }
    format!("{field:?}")
}
fn projects(g: &Game, s: Seat, base: &Side, layout: &Layout) -> bool {
    let mut board = base.clone();
    for sw in &layout.swaps {
        board = apply_move(&board, &sw.enter, sw.x, sw.y)
    }
    for (id, x, y) in &layout.positions {
        let Some(u) = board.units.iter().find(|u| &u.id == id && u.y > 0.) else {
            return false;
        };
        if (u.x, u.y) == (*x, *y) {
            continue;
        }
        if pid(g, s, u).is_none_or(|id| !pokemon::can_be_placed(g, id))
            || board
                .units
                .iter()
                .find(|u| u.x == *x && u.y == *y)
                .is_some_and(|u| pid(g, s, u).is_none_or(|id| !benchable(g, id)))
        {
            return false;
        }
        board = apply_move(&board, id, *x, *y)
    }
    board
        .units
        .iter()
        .zip(&layout.board.units)
        .all(|(a, b)| (a.x, a.y) == (b.x, b.y))
}
fn details(board: &Side) -> [f64; 5] {
    let field: Vec<_> = board.units.iter().filter(|u| u.y > 0.).collect();
    let n = field.len() as f64;
    let min = field.iter().map(|u| u.x).fold(f64::INFINITY, f64::min);
    let max = field.iter().map(|u| u.x).fold(f64::NEG_INFINITY, f64::max);
    let mut carries: Vec<_> = field.iter().filter(|u| ranged(u)).collect();
    carries.sort_by(|a, b| {
        b.items
            .len()
            .cmp(&a.items.len())
            .then_with(|| strength(b).total_cmp(&strength(a)))
    });
    [
        field.iter().map(|u| u.x).sum::<f64>() / (7. * n),
        field.iter().filter(|u| u.y == 3.).count() as f64 / n,
        (max - min) / 7.,
        carries.first().map_or(0.5, |u| u.x / 7.),
        carries.first().map_or(0.5, |u| (u.y - 1.) / 2.),
    ]
}
pub fn plan_combat_lineup(
    g: &mut Game,
    s: Seat,
    scouts: &[Option<Side>],
    mode: u32,
    forecast: &[OpponentForecast],
    select: bool,
) -> Option<LineupPlan> {
    plan_combat_lineup_with(g,s,scouts,mode,forecast,select,false)
}
pub(crate) fn plan_combat_lineup_with(
    g: &mut Game, s: Seat, scouts: &[Option<Side>], mode:u32, forecast:&[OpponentForecast], select:bool, legacy:bool,
) -> Option<LineupPlan> {
    let stage = g.state.stage_level;
    let life = g.world.players[s].life;
    let joint = mode >= 2;
    if select && g.state.phase != GamePhaseState::PICK
        || pve::pve_stage(g, stage).is_some()
        || stage
            < (if mode == 3 {
                13.
            } else if joint {
                17.
            } else {
                20.
            })
        || !joint && stage < 24. && life > 65.
    {
        return None;
    }
    let board = scouts.get(s)?.as_ref()?;
    let mut bench: Vec<_> = board
        .units
        .iter()
        .filter(|u| {
            u.y == 0.
                && pid(g, s, u).is_some_and(|id| {
                    pokemon::can_be_placed(g, id)
                        && pokemon::does_count_for_team_size(g, id)
                        && ordinary(g, id)
                })
        })
        .collect();
    bench.sort_by(|a, b| strength(b).total_cmp(&strength(a)));
    bench.truncate(4);
    if !joint && bench.is_empty() {
        return None;
    }
    let field: Vec<_> = board
        .units
        .iter()
        .filter(|u| {
            u.y > 0.
                && pid(g, s, u).is_some_and(|id| {
                    benchable(g, id) && pokemon::does_count_for_team_size(g, id) && ordinary(g, id)
                })
        })
        .collect();
    let mut swaps = vec![];
    for enter in &bench {
        for leave in &field {
            if super::route::blocks_swap(g, s, g.world[pid(g, s, enter)?].name, g.world[pid(g, s, leave)?].name) {
                continue;
            }
            if let Some(reclaim) = reclaim(g, pid(g, s, enter)?, pid(g, s, leave)?) {
                swaps.push(Swap {
                    enter: enter.id.clone(),
                    leave: leave.id.clone(),
                    x: leave.x,
                    y: leave.y,
                    reclaim,
                })
            }
        }
    }
    if !joint && swaps.is_empty() {
        return None;
    }
    let equipment = traits(g, s, board).1;
    let base = plan(g, s, board, &[], &equipment)?;
    let mut singles: Vec<_> = swaps
        .into_iter()
        .filter_map(|sw| plan(g, s, board, &[sw], &equipment))
        .collect();
    singles.sort_by(|a, b| b.estimate.total_cmp(&a.estimate));
    let mut shortlist: Vec<_> = (0..singles.len().min(6)).collect();
    for u in bench {
        if let Some(i) = singles.iter().position(|l| l.swaps[0].enter == u.id) {
            if !shortlist.contains(&i) {
                shortlist.push(i)
            }
        }
    }
    let mut paired = vec![];
    for (i, a) in shortlist.iter().enumerate() {
        for b in &shortlist[i + 1..] {
            let (a, b) = (&singles[*a].swaps[0], &singles[*b].swaps[0]);
            if a.enter != b.enter && a.leave != b.leave {
                if let Some(layout) = plan(g, s, board, &[a.clone(), b.clone()], &equipment) {
                    paired.push(layout)
                }
            }
        }
    }
    paired.sort_by(|a, b| b.estimate.total_cmp(&a.estimate));
    let mut distinct: Vec<(String, Layout)> = vec![];
    let mut add = |key: String, layout: Layout| {
        if let Some(e) = distinct.iter_mut().find(|(k, _)| *k == key) {
            e.1 = layout
        } else {
            distinct.push((key, layout))
        }
    };
    for layout in [
        singles.first(),
        paired.first(),
        singles.get(1),
        paired.get(1),
    ]
    .into_iter()
    .flatten()
    {
        if layout.estimate < base.estimate - if layout.swaps.len() == 1 { 6. } else { 4. } {
            continue;
        }
        let mut keys: Vec<_> = layout
            .swaps
            .iter()
            .map(|sw| format!("{}/{}", sw.enter, sw.leave))
            .collect();
        keys.sort();
        add(keys.join(","), layout.clone())
    }
    let mut threats: Vec<(&Side, bool, f64)> = vec![];
    let mut coverage = 0.;
    if joint {
        for f in forecast {
            if let Some(side) = &scouts[f.player] {
                threats.push((side, f.ghost, f.probability));
                coverage += f.probability;
                if threats.len() == 3 {
                    break;
                }
            }
        }
        if coverage < 0.6 {
            return None;
        }
        for threat in &mut threats {
            threat.2 /= coverage
        }
        for (i, l) in [Some(&base), singles.first(), paired.first()]
            .into_iter()
            .enumerate()
        {
            if let Some(l) = l {
                for v in variants(g, s, l)
                    .into_iter()
                    .take(if i == 0 { usize::MAX } else { 3 })
                {
                    let key = v
                        .board
                        .units
                        .iter()
                        .filter(|u| u.y > 0.)
                        .map(|u| format!("{}/{}/{}", u.id, u.x, u.y))
                        .collect::<Vec<_>>()
                        .join(",");
                    add(key, v)
                }
            }
        }
    } else {
        let opp = |i: Seat| {
            g.state.players[s]
                .opponents
                .iter()
                .find(|(id, _)| id == &g.world.players[i].id)
                .map_or(0., |(_, n)| *n)
        };
        let mut enemies: Vec<_> = (0..g.seats())
            .filter(|&i| i != s && scouts[i].is_some())
            .collect();
        enemies.sort_by(|&a, &b| {
            opp(a)
                .total_cmp(&opp(b))
                .then_with(|| g.world.players[b].life.total_cmp(&g.world.players[a].life))
        });
        for i in enemies.into_iter().take(2) {
            threats.push((scouts[i].as_ref().unwrap(), false, 0.5))
        }
        if threats.len() == 1 {
            threats.push(threats[0])
        }
    }
    if distinct.is_empty() || threats.is_empty() {
        return None;
    }
    let mut keys = vec![signature(board)];
    let layouts = distinct
        .iter()
        .map(|(_, l)| {
            let legal = l.swaps.iter().all(|sw| {
                get_pokemon_at(&g.world, s, sw.x as i32, sw.y as i32)
                    .is_some_and(|id| g.world[id].id == sw.leave)
                    && g.world.players[s]
                        .board
                        .keys()
                        .iter()
                        .any(|id| g.world[*id].id == sw.enter && g.world[*id].position_y == 0)
            }) && (!select || projects(g, s, board, l));
            let signature = if select && legal {
                let k = signature(&l.board);
                keys.iter().position(|v| v == &k).unwrap_or_else(|| {
                    keys.push(k);
                    keys.len() - 1
                })
            } else {
                0
            };
            let changes = board
                .units
                .iter()
                .zip(&l.board.units)
                .enumerate()
                .filter(|(_, (a, b))| a.x != b.x || a.y != b.y || a.items != b.items)
                .map(|(i, (a, b))| (i, b.x, b.y, (a.items != b.items).then(|| b.items.clone())))
                .collect();
            lineup::Layout {
                legal,
                signature,
                changes,
            }
        })
        .collect();
    let trials = threats
        .into_iter()
        .enumerate()
        .map(|(i, (opponent, ghost, probability))| lineup::Trial {
            opponent: opponent.clone(),
            ghost,
            probability,
            red: !ghost && i % 2 == 1,
            seed: stage * 541. + i as f64 * 59. + life * 17.,
        })
        .collect();
    let request = lineup::Lineup {
        player: board.clone(),
        stage,
        life,
        rule: g.state.special_game_rule.map(|r| r.as_str().into()),
        joint,
        select,
        layouts,
        trials,
    };
    let decision = lineup::choose_live(&request,legacy)?;
    if decision.proposals.is_empty() {
        return None;
    }
    let current = details(board);
    let mut plan = LineupPlan {
        layouts: vec![],
        proposals: vec![],
    };
    for p in decision.proposals {
        let l = &distinct[p.index].1;
        let changed = l
            .positions
            .iter()
            .filter(|(id, x, y)| {
                g.world.players[s].board.keys().iter().any(|key| {
                    let u = &g.world[*key];
                    u.id == *id && (u.position_x as f64, u.position_y as f64) != (*x, *y)
                })
            })
            .count();
        let formation = select.then(|| {
            let values = details(&l.board);
            std::array::from_fn(|i| values[i] - current[i])
        });
        plan.proposals.push(LineupProposal {
            initial_gain: p.initial_gain,
            confirmation_gain: p.confirmation_gain,
            position_change_count: changed,
            swap_count: l.swaps.len(),
            forecast_coverage: coverage,
            formation,
        });
        plan.layouts.push(l.clone())
    }
    Some(plan)
}
pub fn apply_combat_lineup(g: &mut Game, s: Seat, plan: &LineupPlan, selected: usize) -> bool {
    let Some(l) = selected.checked_sub(1).and_then(|i| plan.layouts.get(i)) else {
        return false;
    };
    let lookup = |g: &Game, id: &str| {
        g.world.players[s]
            .board
            .keys()
            .into_iter()
            .find(|key| g.world[*key].id == id)
    };
    for sw in &l.swaps {
        let Some(id) = lookup(g, &sw.enter) else {
            return false;
        };
        move_unit(g, s, id, sw.x as i32, sw.y as i32);
        if lookup(g, &sw.enter).is_some_and(|id| g.world[id].position_y == 0) {
            return false;
        }
    }
    for (uid, x, y) in &l.positions {
        if let Some(id) = lookup(g, uid) {
            if (g.world[id].position_x, g.world[id].position_y) != (*x as i32, *y as i32) {
                move_unit(g, s, id, *x as i32, *y as i32)
            }
        }
    }
    for sw in &l.swaps {
        for i in &sw.reclaim {
            if let Some(id) = lookup(g, &sw.enter) {
                if g.world[id].position_y > 0 && g.world.players[s].items.contains(i) {
                    equip(g, s, *i, id)
                }
            }
        }
    }
    true
}
