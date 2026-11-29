//! Endgame scouting for optional bench swaps, individual held items and drafts.
use super::{
    scoring::{active, benchable, move_unit},
    tactics::{apply_move, capture_side, pid, stat},
};
use crate::{
    data::data,
    enums::*,
    game::{Game, Seat, pokemon, pve},
    models::{
        player::{Side, Unit},
        pokemon::Pid,
    },
    trace::{FightCase, value_fight},
};
pub(super) fn opponents(g: &Game, s: Seat, minimum: usize) -> Vec<Side> {
    let mut foes: Vec<_> = (0..g.seats())
        .filter(|&i| i != s && g.state.players[i].alive && active(g, i).len() >= minimum)
        .collect();
    let encounters = |i| {
        g.state.players[s]
            .opponents
            .iter()
            .find(|(k, _)| k == &g.world.players[i as usize].id)
            .map_or(0., |(_, n)| *n)
    };
    foes.sort_by(|&a, &b| {
        encounters(a)
            .total_cmp(&encounters(b))
            .then_with(|| g.world.players[b].life.total_cmp(&g.world.players[a].life))
    });
    foes.into_iter().map(|id| capture_side(g, id)).collect()
}
pub(super) fn fight(
    board: &Side,
    opponent: &Side,
    stage: f64,
    rule: Option<SpecialGameRule>,
    seed: f64,
    red: bool,
) -> Option<(f64, i32, i32)> {
    let (blue, red_side) = if red {
        (opponent, board)
    } else {
        (board, opponent)
    };
    let case = FightCase {
        id: "late-combat".into(),
        stage,
        rule: rule.map(|r| r.as_str().into()),
        seed,
        blue: blue.clone(),
        red: red_side.clone(),
        ghost: None,
        pve: None,
        tick_ms: Some(25.),
    };
    let result = value_fight(&case, red);
    if !result.unsupported.is_empty() {
        return None;
    }
    let blue = !red;
    let draw = result.winner == "draw";
    let win = !draw && (result.winner == "blue") == blue;
    let swing = if win {
        result.round_damage[usize::from(red)]
    } else if draw {
        -(stage / 2.).ceil()
    } else {
        -result.round_damage[usize::from(blue)]
    };
    Some((
        swing,
        (result.remaining[usize::from(red)] as i32) - (result.remaining[usize::from(blue)] as i32),
        if win {
            1
        } else if draw {
            0
        } else {
            -1
        },
    ))
}
pub(super) struct Evaluator {
    pub board: Side,
    threats: Vec<Side>,
    stage: f64,
    rule: Option<SpecialGameRule>,
}
impl Evaluator {
    pub fn new(g: &mut Game, s: Seat) -> Option<Self> {
        let stage = g.state.stage_level;
        if stage < 18. || pve::pve_stage(g, stage).is_some() || active(g, s).len() < 5 {
            return None;
        }
        let mut threats = opponents(g, s, 5);
        threats.truncate(2);
        if threats.is_empty() {
            return None;
        }
        Some(Self {
            stage,
            threats,
            board: capture_side(g, s),
            rule: g.state.special_game_rule,
        })
    }
    pub fn score(&self, team: &Side) -> Option<Vec<f64>> {
        let mut scores = vec![];
        for (i, opp) in self.threats.iter().enumerate() {
            for red in [false, true] {
                scores.push(
                    fight(
                        team,
                        opp,
                        self.stage,
                        self.rule,
                        self.stage * 577. + i as f64,
                        red,
                    )?
                    .0,
                )
            }
        }
        Some(scores)
    }
}
pub(super) fn test_item_holder(g: &mut Game, s: Seat, item: Item, holders: &[Pid]) -> Option<Pid> {
    if holders.len() < 2
        || ITEM_COMPONENTS.contains(&item)
        || synergy_given_by_item(item).is_some()
        || UNHOLDABLE_ITEMS.contains(&item)
        || data()
            .item_effects
            .get(&item)
            .is_some_and(|es| es.iter().any(|e| e.base == "OnItemDroppedEffect"))
    {
        return None;
    }
    let eligible: Vec<_> = holders
        .iter()
        .take(3)
        .copied()
        .filter(|&id| {
            let u = &g.world[id];
            u.can_hold_items
                && u.evolution_rule != "item"
                && !data()
                    .passive_effects
                    .get(&u.passive)
                    .is_some_and(|es| es.iter().any(|e| e.base == "OnItemDroppedEffect"))
        })
        .collect();
    if eligible.len() < 2 || eligible[0] != holders[0] {
        return None;
    }
    let evaluator = Evaluator::new(g, s)?;
    let sample = |id: Pid| {
        let mut board = evaluator.board.clone();
        let u = board.units.iter_mut().find(|u| u.id == g.world[id].id)?;
        u.items.push(item.as_str().into());
        evaluator.score(&board)
    };
    let baseline = sample(eligible[0])?;
    let mut best = eligible[0];
    let mut gain = 2.;
    for &id in &eligible[1..] {
        let Some(scores) = sample(id) else { continue };
        let deltas: Vec<_> = scores.iter().zip(&baseline).map(|(a, b)| a - b).collect();
        let mean = deltas.iter().sum::<f64>() / deltas.len() as f64;
        if !deltas.iter().any(|v| *v < -2.)
            && mean > gain
            && deltas.iter().filter(|v| **v > 0.).count() >= deltas.len().div_ceil(2)
        {
            gain = mean;
            best = id
        }
    }
    Some(best)
}
pub(super) fn search_bench(g: &mut Game, s: Seat) {
    let Some(e) = Evaluator::new(g, s) else {
        return;
    };
    let Some(baseline) = e.score(&e.board) else {
        return;
    };
    let strength = |u: &Unit| {
        stat(u, "maxHP", 0.) / 24.
            + u.stars.unwrap_or(1.) * 5.
            + u.items.len() as f64 * 6.
            + stat(u, "atk", 0.) / 3.
    };
    let mut enters: Vec<_> = e
        .board
        .units
        .iter()
        .filter(|u| {
            u.y == 0.
                && pid(g, s, u).is_some_and(|id| {
                    pokemon::can_be_placed(g, id) && pokemon::does_count_for_team_size(g, id)
                })
        })
        .collect();
    enters.sort_by(|a, b| strength(b).total_cmp(&strength(a)));
    let mut exits: Vec<_> = e
        .board
        .units
        .iter()
        .filter(|u| {
            u.y > 0.
                && u.items.is_empty()
                && pid(g, s, u)
                    .is_some_and(|id| benchable(g, id) && pokemon::does_count_for_team_size(g, id))
        })
        .collect();
    exits.sort_by(|a, b| strength(a).total_cmp(&strength(b)));
    let life = g.world.players[s].life;
    let danger = life <= (g.state.stage_level / 2.).ceil() + active(g, s).len() as f64;
    let value = |scores: &[f64]| {
        scores.iter().sum::<f64>() / scores.len() as f64
            - if danger {
                12. * scores.iter().filter(|v| -**v >= life).count() as f64 / scores.len() as f64
            } else {
                0.
            }
    };
    let mut singles = vec![];
    for enter in enters.into_iter().take(3) {
        for &exit in exits
            .iter()
            .filter(|u| {
                (stat(u, "range", 1.) > 1.) == (stat(enter, "range", 1.) > 1.)
                    && strength(enter) + 8. >= strength(u)
            })
            .take(2)
        {
            let next = apply_move(&e.board, &enter.id, exit.x, exit.y);
            if let Some(scores) = e.score(&next) {
                singles.push((enter, exit, next, value(&scores)))
            }
        }
    }
    singles.sort_by(|a, b| b.3.total_cmp(&a.3));
    let Some((enter, exit, next, mut gain)) = singles.first().cloned() else {
        return;
    };
    let mut moves = vec![(enter, exit)];
    for (a, b, _, _) in singles
        .iter()
        .filter(|(a, b, _, _)| a.id != enter.id && b.id != exit.id)
        .take(2)
    {
        if let Some(scores) = e.score(&apply_move(&next, &a.id, b.x, b.y)) {
            let v = value(&scores);
            if v > gain + 1. {
                gain = v;
                moves = vec![(enter, exit), (a, b)]
            }
        }
    }
    if gain < value(&baseline) + 3. {
        return;
    }
    for (enter, exit) in moves {
        if let Some(id) = pid(g, s, enter) {
            move_unit(g, s, id, exit.x as i32, exit.y as i32);
            if pid(g, s, enter).is_some_and(|id| g.world[id].position_y == 0) {
                break;
            }
        }
    }
}
