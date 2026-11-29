//! Per-seat reversible preparation and move-visit telemetry.
use super::{actions::ActionView, features::ordinary_position};
use crate::{
    game::{Game, Seat, enums::GamePhaseState},
    models::pokemon::Pid,
    training::ActionOption,
};
use serde_json::{Value, json};

pub(super) fn reversible_unit(g: &Game, id: Pid) -> bool {
    let u = &g.world[id];
    ordinary_position(g, id)
        && (u.position_y > 0 || u.items.is_empty() && u.tm == crate::enums::Ability::DEFAULT)
}
fn at(g: &Game, s: Seat, x: i32, y: i32) -> Option<Pid> {
    g.world.players[s]
        .board
        .keys()
        .into_iter()
        .find(|id| g.world[*id].position_x == x && g.world[*id].position_y == y)
}
type Layout = Vec<(Pid, i32, i32)>;
fn layout(g: &Game, s: Seat) -> Layout {
    g.world.players[s]
        .board
        .keys()
        .into_iter()
        .map(|id| (id, g.world[id].position_x, g.world[id].position_y))
        .collect()
}
enum Reversal {
    Lock {
        stage: u32,
        shop: Vec<crate::enums::Pkm>,
        locked: bool,
    },
    Move {
        stage: u32,
        source: Pid,
        target: Option<Pid>,
        from: (i32, i32),
        to: (i32, i32),
    },
}
impl Reversal {
    fn new(g: &Game, s: Seat, a: &Value) -> Option<Self> {
        let stage = g.state.stage_level as u32;
        let p = &g.state.players[s];
        if a["type"] == "lock" {
            return Some(Self::Lock {
                stage,
                shop: p.shop.clone(),
                locked: !p.shop_locked,
            });
        }
        if a["type"] != "move" {
            return None;
        }
        let source = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .find(|id| a["id"] == g.world[*id].id)?;
        let u = &g.world[source];
        let from = (u.position_x, u.position_y);
        let to = (a["x"].as_i64()? as i32, a["y"].as_i64()? as i32);
        if from == to
            || (from.1 == 0) != (to.1 == 0)
            || !reversible_unit(g, source)
            || to.1 == 0 && (from.0 == 7 || to.0 == 7)
        {
            return None;
        }
        let target = at(g, s, to.0, to.1);
        if target.is_some_and(|id| !reversible_unit(g, id)) {
            return None;
        }
        Some(Self::Move {
            stage,
            source,
            target,
            from,
            to,
        })
    }
    fn applies(&self, g: &Game, s: Seat) -> bool {
        let current = g.state.stage_level as u32;
        match self {
            Self::Lock {
                stage,
                shop,
                locked,
            } => {
                *stage == current
                    && g.state.players[s].shop_locked == *locked
                    && &g.state.players[s].shop == shop
            }
            Self::Move {
                stage,
                source,
                target,
                from,
                to,
            } => {
                *stage == current
                    && at(g, s, to.0, to.1) == Some(*source)
                    && at(g, s, from.0, from.1) == *target
            }
        }
    }
    fn inverse(&self, g: &Game, a: &Value) -> bool {
        match self {
            Self::Lock { .. } => a["type"] == "lock",
            Self::Move {
                source,
                target,
                from,
                to,
                ..
            } => {
                a["type"] == "move"
                    && (a["id"] == g.world[*source].id && a["x"] == from.0 && a["y"] == from.1
                        || target.is_some_and(|id| {
                            a["id"] == g.world[id].id && a["x"] == to.0 && a["y"] == to.1
                        }))
            }
        }
    }
}
#[derive(Default)]
pub(super) struct History {
    pub penalty: Option<f64>,
    reversal: Option<Reversal>,
    inverses: Vec<usize>,
    target: Option<Layout>,
    pub reversals: [usize; 4],
    pub visits: [usize; 10],
}
impl History {
    pub fn ordinary_reposition(g: &Game, s: Seat, a: &Value) -> bool {
        a["y"].as_i64().is_some_and(|y| y > 0)
            && matches!(Reversal::new(g, s, a), Some(Reversal::Move { .. }))
    }
    pub fn annotate<A: ActionView>(
        &mut self,
        g: &Game,
        s: Seat,
        actions: &[A],
        options: &mut [ActionOption],
        visit: bool,
    ) {
        self.inverses.clear();
        self.target = None;
        if g.state.phase != GamePhaseState::PICK {
            return;
        }
        let undo = self.reversal.as_ref().filter(|r| r.applies(g, s));
        for (i, (a, o)) in actions.iter().zip(options).enumerate() {
            if let (Some(penalty), Some(r)) = (self.penalty, undo)
                && a.with_value(|a| r.inverse(g, a))
            {
                self.inverses.push(i);
                if penalty != 0. {
                    if matches!(r, Reversal::Lock { .. }) {
                        o.kind_bias = Some(-penalty);
                    } else {
                        o.bias = Some(o.bias.unwrap_or(0.) - penalty);
                    }
                }
            }
            if visit && matches!(o.kind.as_str(), "move" | "switch") {
                if let Some(v) = &o.move_visit {
                    self.visits[0] += 1;
                    self.visits[1] += v[1] as usize;
                    self.visits[2] += v[2] as usize;
                    self.visits[3] += v[3] as usize;
                } else {
                    self.visits[9] += 1;
                }
            }
        }
    }
    pub fn select(&mut self, g: &Game, s: Seat, i: usize, a: &Value, o: &ActionOption) {
        if !self.inverses.is_empty() {
            let k = if matches!(self.reversal, Some(Reversal::Lock { .. })) {
                0
            } else {
                2
            };
            self.reversals[k] += 1;
            if self.inverses.contains(&i) {
                self.reversals[k + 1] += 1;
            }
        }
        if a["type"] == "advance" && self.penalty.is_some() {
            self.reversal = None;
        }
        if let Some(v) = &o.move_visit {
            let mut board = layout(g, s);
            let (x, y) = (
                a["x"].as_i64().unwrap() as i32,
                a["y"].as_i64().unwrap() as i32,
            );
            let Some(source) = board
                .iter()
                .position(|(id, _, _)| a["id"] == g.world[*id].id)
            else {
                return;
            };
            let (_, sx, sy) = board[source];
            if let Some(target) = board.iter_mut().find(|(_, tx, ty)| *tx == x && *ty == y) {
                target.1 = sx;
                target.2 = sy;
            }
            board[source].1 = x;
            board[source].2 = y;
            self.target = Some(board);
            self.visits[4] += 1;
            self.visits[5] += v[2] as usize;
            self.visits[6] += v[1] as usize;
        }
    }
    pub fn before(&mut self, g: &Game, s: Seat, a: &Value) {
        if self.penalty.is_some() && g.state.phase == GamePhaseState::PICK {
            self.reversal = Reversal::new(g, s, a);
        }
    }
    pub fn after(&mut self, g: &Game, s: Seat) {
        if self.reversal.as_ref().is_some_and(|r| !r.applies(g, s)) {
            self.reversal = None;
        }
        if let Some(target) = self.target.take() {
            self.visits[if layout(g, s) == target { 7 } else { 8 }] += 1;
        }
    }
}
pub(super) fn audit<const N: usize>(
    rows: impl Iterator<Item = [usize; N]>,
    keys: [&str; N],
) -> Value {
    let mut sum = [0usize; N];
    for row in rows {
        for (x, y) in sum.iter_mut().zip(row) {
            *x += y;
        }
    }
    let mut v = json!({});
    for (k, n) in keys.into_iter().zip(sum) {
        v[k] = json!(n);
    }
    v
}
pub(super) const REVERSALS: [&str; 4] =
    ["lockOffered", "lockSelected", "moveOffered", "moveSelected"];
pub(super) const VISITS: [&str; 10] = [
    "offered",
    "newTargets",
    "revisitTargets",
    "otherContextTargets",
    "selected",
    "selectedRepeat",
    "selectedNew",
    "positionMatches",
    "positionDivergences",
    "skipped",
];
