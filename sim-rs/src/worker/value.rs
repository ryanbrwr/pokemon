//! State capture and inference from full-match/value-search.ts.
use crate::{
    enums::{Item, Pkm, Synergy},
    game::{Game, Seat, pokemon, shop::get_buy_price, utils::max_team_size},
    policy::{SpendingIntent, SpendingState, capture_side},
    trace::{FightCase, value_fight},
};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ValueState {
    pub s: Vec<f64>,
    pub u: Vec<Vec<f64>>,
    pub sh: Vec<usize>,
    pub r: Vec<Vec<f64>>,
}
pub fn value_vocabulary() -> serde_json::Value {
    serde_json::json!(Pkm::ALL.len() + 1)
}
fn component(item: &Item) -> bool {
    matches!(
        item,
        Item::MIRACLE_SEED
            | Item::MYSTIC_WATER
            | Item::HEART_SCALE
            | Item::NEVER_MELT_ICE
            | Item::CHARCOAL
            | Item::MAGNET
            | Item::BLACK_GLASSES
            | Item::TWISTED_SPOON
            | Item::FOSSIL_STONE
            | Item::SILK_SCARF
    )
}
fn cap(x: f64, limit: f64) -> f64 {
    x.clamp(-limit, limit)
}
pub fn value_state(g: &Game, seat: Seat, spending: &SpendingState) -> ValueState {
    let p = &g.world.players[seat];
    let gp = &g.state.players[seat];
    let stage = g.state.stage_level;
    let rule = g.state.special_game_rule;
    let ids = p.board.keys();
    let team = ids
        .iter()
        .filter(|id| g.world[**id].position_y > 0 && pokemon::does_count_for_team_size(g, **id))
        .count();
    let units: Vec<_> = ids.iter().map(|id| &g.world[*id]).collect();
    let field = units.iter().filter(|u| u.position_y > 0).count();
    let mut rivals: Vec<_> = (0..g.seats())
        .filter(|&s| s != seat && g.state.players[s].alive)
        .collect();
    rivals.sort_by(|a, b| {
        g.world.players[*b]
            .life
            .total_cmp(&g.world.players[*a].life)
    });
    let mut combat = [0.; 5];
    if field > 0 {
        let side = capture_side(g, seat);
        let mut swings = Vec::new();
        for (i, &s) in rivals.iter().enumerate() {
            let enemy = capture_side(g, s);
            if !enemy.units.iter().any(|u| u.y > 0.) {
                continue;
            }
            let red = i % 2 == 1;
            let (blue, right) = if red {
                (enemy, side.clone())
            } else {
                (side.clone(), enemy)
            };
            let case = FightCase {
                id: "value".into(),
                blue,
                red: right,
                stage,
                seed: stage * 131. + i as f64,
                ghost: None,
                pve: Some(false),
                rule: rule.map(|r| r.as_str().into()),
                tick_ms: Some(25.),
            };
            let result = value_fight(&case, red);
            if !result.unsupported.is_empty() {
                continue;
            }
            swings.push(match (result.winner, red) {
                ("blue", false) => result.round_damage[0],
                ("blue", true) => -result.round_damage[0],
                ("red", true) => result.round_damage[1],
                ("red", false) => -result.round_damage[1],
                _ => -(stage / 2.).ceil(),
            });
        }
        let n = swings.len() as f64;
        if n > 0. {
            combat = [
                1.,
                swings.iter().filter(|x| **x > 0.).count() as f64 / n,
                cap(swings.iter().sum::<f64>() / n / 20., 2.),
                cap(
                    swings.iter().copied().fold(f64::INFINITY, f64::min) / 20.,
                    2.,
                ),
                cap(
                    swings.iter().copied().fold(f64::NEG_INFINITY, f64::max) / 20.,
                    2.,
                ),
            ]
        }
    }
    let last = p.history.last().map(|h| h.result.as_str());
    let mut s = vec![
        stage / 35.,
        p.life / 100.,
        cap(p.money / 60., 2.),
        p.level / 9.,
        cap(p.experience / gp.experience_manager.exp_needed.max(1.), 1.),
        cap(p.streak / 8., 1.),
        cap(p.shop_free_rolls / 5., 1.),
        g.state.players.iter().filter(|o| o.alive).count() as f64 / 8.,
        (1 + rivals
            .iter()
            .filter(|s| g.world.players[**s].life > p.life)
            .count()) as f64
            / 8.,
        f64::from(last == Some("DEFEAT")),
        f64::from(last == Some("WIN")),
        (p.money / 10.).floor().min(5.) / 5.,
        team as f64 / 9.,
        max_team_size(p.level, rule) / 9.,
        (units.len() - field) as f64 / 8.,
        cap(p.items.len() as f64 / 10., 1.),
        cap(
            p.items.iter().filter(|v| !component(v)).count() as f64 / 5.,
            1.,
        ),
        f64::from(spending.eligible),
        f64::from(spending.can_level),
        f64::from(spending.can_roll),
        spending.features[5],
        cap(gp.choices.len() as f64 / 3., 1.),
    ];
    s.extend(combat);
    s.extend(
        Synergy::ALL
            .iter()
            .map(|t| cap(p.synergies.get(*t).unwrap_or(0.) / 9., 1.)),
    );
    let u = units
        .iter()
        .map(|u| {
            vec![
                (u.name as usize + 1) as f64,
                f64::from(u.position_y > 0),
                u.stars / 3.,
                u.position_y as f64 / 3.,
                u.position_x as f64 / 7.,
                u.items.len() as f64 / 3.,
                u.items.values().iter().filter(|i| !component(i)).count() as f64 / 3.,
                cap(get_buy_price(g, u.name, rule) / 10., 3.),
                cap(u.max_hp / 1000., 3.),
                cap(u.atk / 50., 3.),
                cap(u.range / 4., 1.),
                cap(
                    units.iter().filter(|o| o.name == u.name).count() as f64 / 3.,
                    3.,
                ),
            ]
        })
        .collect();
    let sh = gp
        .shop
        .iter()
        .filter(|n| **n != Pkm::DEFAULT)
        .map(|n| *n as usize + 1)
        .collect();
    let r = rivals
        .iter()
        .map(|s| {
            let o = &g.world.players[*s];
            let b: Vec<_> = o
                .board
                .keys()
                .into_iter()
                .map(|id| &g.world[id])
                .filter(|u| u.position_y > 0)
                .collect();
            vec![
                o.life / 100.,
                o.level / 9.,
                cap(b.iter().map(|u| u.stars).sum::<f64>() / 24., 2.),
                b.len() as f64 / 9.,
                cap(
                    b.iter().map(|u| u.items.len()).sum::<usize>() as f64 / 20.,
                    2.,
                ),
                cap(o.streak / 8., 1.),
                cap((o.life - p.life) / 100., 1.),
            ]
        })
        .collect();
    ValueState { s, u, sh, r }
}
#[derive(Clone, Deserialize)]
struct Layer {
    w: Vec<Vec<f64>>,
    b: Vec<f64>,
}
#[derive(Clone, Deserialize)]
struct Fixture {
    state: ValueState,
    intent: usize,
    expected: f64,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValueModel {
    version: u32,
    kind: String,
    margin: f64,
    vocabulary: usize,
    scalar_width: usize,
    unit_width: usize,
    rival_width: usize,
    embedding: Vec<Vec<f64>>,
    unit: Layer,
    rival: Layer,
    trunk: Vec<Layer>,
    #[serde(default)]
    fixtures: Vec<Fixture>,
}
impl Layer {
    fn affine(&self, input: &[f64], relu: bool) -> Result<Vec<f64>, String> {
        if self.w.len() != self.b.len() || self.w.iter().any(|r| r.len() != input.len()) {
            return Err("placement model layer shape mismatch".into());
        }
        Ok(self
            .w
            .iter()
            .zip(&self.b)
            .map(|(r, b)| {
                let x = r.iter().zip(input).fold(*b, |s, (w, x)| s + w * x);
                if relu { x.max(0.) } else { x }
            })
            .collect())
    }
}
fn pool(rows: &[Vec<f64>], width: usize) -> Vec<f64> {
    let mut out = vec![0.; width * 2];
    for row in rows {
        for (i, &x) in row.iter().enumerate() {
            out[i] += x / rows.len() as f64;
            out[width + i] = out[width + i].max(x)
        }
    }
    out
}
impl ValueModel {
    pub fn read(path: &Path) -> Result<Self, String> {
        let m: Self = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if m.version != 2
            || m.kind != "placement-value"
            || m.vocabulary != Pkm::ALL.len() + 1
            || m.scalar_width != 27 + Synergy::ALL.len()
            || m.unit_width != 11
            || m.rival_width != 7
            || m.margin < 0.
            || m.embedding.len() != m.vocabulary
            || m.embedding.is_empty()
            || m.embedding.iter().any(|r| r.len() != m.embedding[0].len())
            || m.trunk.is_empty()
        {
            return Err("placement value model does not match featurizer".into());
        }
        for f in &m.fixtures {
            if (m.expected(&f.state, f.intent)? - f.expected).abs() > 1e-3 {
                return Err("placement value model disagrees with fixture".into());
            }
        }
        Ok(m)
    }
    pub fn expected(&self, state: &ValueState, intent: usize) -> Result<f64, String> {
        let mut field = vec![];
        let mut bench = vec![];
        for u in &state.u {
            if u.len() != 12 {
                return Err("invalid value unit".into());
            }
            let mut x = self
                .embedding
                .get(u[0] as usize)
                .ok_or("unknown value unit")?
                .clone();
            x.extend(&u[1..]);
            let out = self.unit.affine(&x, true)?;
            if u[1] == 1. {
                field.push(out)
            } else {
                bench.push(out)
            }
        }
        let mut shop = vec![0.; self.embedding[0].len()];
        for &idx in &state.sh {
            for (v, x) in shop
                .iter_mut()
                .zip(self.embedding.get(idx).ok_or("unknown shop unit")?)
            {
                *v += x / state.sh.len() as f64
            }
        }
        let rivals = state
            .r
            .iter()
            .map(|r| self.rival.affine(r, true))
            .collect::<Result<Vec<_>, _>>()?;
        let mut x = state.s.clone();
        x.extend(pool(&field, self.unit.b.len()));
        x.extend(pool(&bench, self.unit.b.len()));
        x.extend(shop);
        x.extend(pool(&rivals, self.rival.b.len()));
        x.extend((0..4).map(|i| f64::from(i == intent)));
        for (i, l) in self.trunk.iter().enumerate() {
            x = l.affine(&x, i + 1 != self.trunk.len())?
        }
        if x.len() != 8 {
            return Err("expected eight placement logits".into());
        }
        let peak = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let weights: Vec<_> = x.iter().map(|x| crate::js::exp(x - peak)).collect();
        let sum = weights.iter().sum::<f64>();
        Ok(weights
            .iter()
            .enumerate()
            .map(|(i, w)| (i + 1) as f64 * w / sum)
            .sum())
    }
    pub fn choose(
        &self,
        g: &Game,
        s: Seat,
        spending: &SpendingState,
    ) -> Result<(SpendingIntent, f64), String> {
        if !spending.eligible {
            return Ok((SpendingIntent::Craft, 0.));
        }
        let state = value_state(g, s, spending);
        let baseline = self.expected(&state, 0)?;
        let mut best = baseline - self.margin;
        let mut intent = SpendingIntent::Craft;
        for (i, choice, allow) in [
            (1, SpendingIntent::Bank, true),
            (2, SpendingIntent::Level, spending.can_level),
            (3, SpendingIntent::Roll, spending.can_roll),
        ] {
            if allow {
                let v = self.expected(&state, i)?;
                if v < best {
                    best = v;
                    intent = choice
                }
            }
        }
        Ok((
            intent,
            if intent == SpendingIntent::Craft {
                0.
            } else {
                baseline - best
            },
        ))
    }
}
