//! Gold attribution around each real dispatch, including its nested commands.
use crate::game::{Game, Seat, commands::Command, shop::get_sell_price};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
struct Audit {
    game: usize,
    rows: [Map<String, Value>; 8],
    unanswered: [bool; 8],
}
thread_local! {static ACTIVE:RefCell<Option<Audit>>=const{RefCell::new(None)};}
pub(super) struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        ACTIVE.with(|a| *a.borrow_mut() = None);
    }
}
pub(super) fn begin(g: &Game) -> Guard {
    ACTIVE.with(|a| {
        *a.borrow_mut() = Some(Audit {
            game: g as *const Game as usize,
            rows: Default::default(),
            unanswered: [false; 8],
        })
    });
    Guard
}
pub(crate) struct Frame {
    money: [f64; 8],
    stage: f64,
    kind: &'static str,
    seat: Option<Seat>,
}
pub(crate) fn before(g: &Game, cmd: &Command) -> Option<Frame> {
    ACTIVE.with(|a| {
        if a.borrow().as_ref()?.game != g as *const Game as usize {
            return None;
        }
        let (kind, seat) = match cmd {
            Command::BuyPokemon { player, .. } => ("buy", Some(*player)),
            Command::SellPokemon { player, .. } => ("sell", Some(*player)),
            Command::ShopReroll { player } => ("reroll", Some(*player)),
            Command::LevelUp { player } => ("xp", Some(*player)),
            Command::Update { .. } => ("income", None),
            _ => ("other", None),
        };
        Some(Frame {
            money: std::array::from_fn(|s| g.world.players[s].money),
            stage: g.state.stage_level,
            kind,
            seat,
        })
    })
}
fn add(row: &mut Map<String, Value>, bucket: &str, key: &str, delta: f64) {
    let value = row.entry(format!("{bucket}/{key}")).or_insert(json!(0));
    *value = json!(value.as_f64().unwrap() + delta);
}
pub(crate) fn after(g: &Game, f: Frame) {
    ACTIVE.with(|a| {
        let mut active = a.borrow_mut();
        let Some(a) = active.as_mut() else {
            return;
        };
        let bucket = if f.stage <= 9. {
            "early"
        } else if f.stage <= 19. {
            "mid"
        } else {
            "late"
        };
        let deltas: [f64; 8] = std::array::from_fn(|s| g.world.players[s].money - f.money[s]);
        let payday = f.kind == "income" && deltas.iter().filter(|&&d| d > 0.).count() >= 2;
        for (s, &d) in deltas.iter().enumerate() {
            if d != 0. {
                add(&mut a.rows[s], bucket, f.kind, d);
            }
            if payday && d > 0. {
                add(
                    &mut a.rows[s],
                    bucket,
                    "interest",
                    g.state.players[s].interest,
                );
                add(&mut a.rows[s], bucket, "paydays", 1.);
            }
        }
        if let Some(s) = f.seat {
            if f.kind == "buy" && deltas[s] < 0. {
                add(&mut a.rows[s], bucket, "buys", 1.);
                a.unanswered[s] = false;
            } else if f.kind == "reroll" {
                add(&mut a.rows[s], bucket, "rerolls", 1.);
                if deltas[s] == 0. {
                    add(&mut a.rows[s], bucket, "freeRerolls", 1.);
                }
                if a.unanswered[s] {
                    add(&mut a.rows[s], bucket, "emptyRerolls", 1.);
                }
                a.unanswered[s] = true;
            }
        }
    })
}
pub(super) fn finish(g: &mut Game, entrants: &[(&str, &crate::policy::Policy); 8]) -> Value {
    let rows = ACTIVE.with(|a| a.borrow_mut().take().unwrap().rows);
    let mut out = vec![];
    for (s, row) in rows.into_iter().enumerate() {
        let retained = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .map(|id| get_sell_price(g, id, g.state.special_game_rule))
            .sum::<f64>();
        let p = &g.world.players[s];
        out.push(json!({"policy":entrants[s].0,"place":g.state.players[s].rank,"rounds":p.history.len(),"endGold":p.money,"retained":retained,"rows":row}));
    }
    json!(out)
}
