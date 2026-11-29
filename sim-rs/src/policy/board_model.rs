//! Forward pass of the fitted whole-board model used by preparation and training anchors.
use super::{
    Policy,
    scoring::{benchable, move_unit, power},
};
use crate::{
    data::data,
    enums::*,
    game::{Game, Seat, pokemon},
    models::pokemon::Pid,
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub stars: f64,
    pub x: i32,
    pub y: i32,
    pub items: Vec<String>,
}
type Rows = Vec<Vec<f64>>;
type Layer = (Rows, Vec<f64>);
#[derive(Deserialize)]
struct Model {
    width: usize,
    scale: f64,
    names: HashMap<String, usize>,
    items: HashMap<String, usize>,
    types: Vec<String>,
    unit: Rows,
    star: Rows,
    place: Rows,
    item: Rows,
    stage: Rows,
    traits: Layer,
    body: Vec<Layer>,
    head: Vec<Layer>,
}
static MODEL: LazyLock<Model> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../full-match/benchmark/board-model-1.json"
    ))
    .unwrap()
});
fn linear(layer: &Layer, input: &[f64]) -> Vec<f64> {
    layer
        .0
        .iter()
        .zip(&layer.1)
        .map(|(w, b)| {
            w.iter()
                .zip(input)
                .fold(*b, |value, (weight, x)| value + weight * x)
        })
        .collect()
}
fn gelu(v: &mut [f64]) {
    for v in v {
        let x = *v;
        let z = x.abs() / std::f64::consts::SQRT_2;
        let t = 1. / (1. + 0.3275911 * z);
        let erf = 1.
            - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
                + 0.254829592)
                * t
                * crate::js::exp(-z * z);
        *v = 0.5 * x * (1. + if x < 0. { -erf } else { erf })
    }
}
pub fn board_known(units: &[Piece]) -> bool {
    !units.is_empty()
        && units.len() <= 12
        && units.iter().all(|u| MODEL.names.contains_key(&u.name))
}
pub fn board_value(units: &[Piece], stage: f64) -> f64 {
    let m = &*MODEL;
    let mut traits = vec![0.; m.types.len()];
    let mut seen = HashSet::new();
    for u in units {
        let name = Pkm::parse(&u.name).unwrap();
        let family = pkm_family(name);
        for t in &data().pokemon_data[&name].types {
            if let Some(i) = m.types.iter().position(|s| s == t.as_str()) {
                if seen.insert((*t, family)) {
                    traits[i] += 1.
                }
            }
        }
    }
    let mut context = linear(&m.traits, &traits);
    let stage = &m.stage[stage.min(39.) as usize];
    for i in 0..m.width {
        context[i] += stage[i]
    }
    let mut pooled = vec![0.; 2 * m.width];
    for u in units {
        let mut token = vec![0.; m.width];
        let mut rows = vec![
            &m.unit[m.names[&u.name]],
            &m.star[u.stars.min(4.) as usize],
            &m.place[(1 + u.x + 8 * (u.y - 1)) as usize],
        ];
        for i in u.items.iter().take(4) {
            rows.push(&m.item[m.items.get(i).copied().unwrap_or(0)])
        }
        for row in rows {
            for i in 0..m.width {
                token[i] += row[i]
            }
        }
        for i in 0..m.width {
            token[i] += context[i]
        }
        for l in &m.body {
            token = linear(l, &token);
            gelu(&mut token)
        }
        for i in 0..m.width {
            pooled[i] += token[i] / units.len() as f64
        }
    }
    pooled[m.width..].copy_from_slice(&context);
    let mut hidden = linear(&m.head[0], &pooled);
    gelu(&mut hidden);
    linear(&m.head[1], &hidden)[0] * m.scale
}
pub fn refine_lineup(g: &mut Game, s: Seat, p: &Policy) -> usize {
    if p.board_model == 0. {
        return 0;
    }
    let margin = [f64::INFINITY, 3., 1.5, 0.5][p.board_model as usize];
    let stage = g.state.stage_level;
    let mut made = 0;
    let piece = |g: &Game, id: Pid, x: i32, y: i32| {
        let u = &g.world[id];
        Piece {
            name: u.name.as_str().into(),
            stars: u.stars,
            x,
            y,
            items: u.items.values().iter().map(|i| i.as_str().into()).collect(),
        }
    };
    for _ in 0..2 {
        let owned = g.world.players[s].board.keys();
        let field: Vec<_> = owned
            .iter()
            .copied()
            .filter(|id| g.world[*id].position_y > 0)
            .collect();
        let board: Vec<_> = field
            .iter()
            .map(|id| piece(g, *id, g.world[*id].position_x, g.world[*id].position_y))
            .collect();
        if field.len() < 3 || !board_known(&board) {
            break;
        }
        let current = board_value(&board, stage);
        let mut bench: Vec<_> = owned
            .iter()
            .copied()
            .filter(|id| {
                g.world[*id].position_y == 0
                    && pokemon::can_be_placed(g, *id)
                    && pokemon::does_count_for_team_size(g, *id)
                    && g.world[*id].name != Pkm::DITTO
                    && !field.iter().any(|f| g.world[*f].name == g.world[*id].name)
            })
            .collect();
        bench.sort_by(|a, b| power(g, *b, p).total_cmp(&power(g, *a, p)));
        let mut best = None;
        for &enter in bench.iter().take(4) {
            for (i, &out) in field.iter().enumerate() {
                if !benchable(g, out) || !pokemon::does_count_for_team_size(g, out) {
                    continue;
                }
                let row = if g.world[enter].range <= 1. { 3 } else { 1 };
                let x = if g.world[out].position_y == row {
                    Some(g.world[out].position_x)
                } else {
                    [3, 4, 2, 5, 1, 6, 0, 7].into_iter().find(|&x| {
                        !field.iter().any(|id| {
                            *id != out
                                && g.world[*id].position_y == row
                                && g.world[*id].position_x == x
                        })
                    })
                };
                let Some(x) = x else { continue };
                let mut new = board.clone();
                new[i] = piece(g, enter, x, row);
                if !board_known(&new) {
                    continue;
                }
                let gain = board_value(&new, stage) - current;
                if gain >= margin && best.is_none_or(|(_, _, _, _, v)| gain > v) {
                    best = Some((enter, out, x, row, gain))
                }
            }
        }
        let Some((enter, out, x, y, _)) = best else {
            break;
        };
        move_unit(
            g,
            s,
            enter,
            g.world[out].position_x,
            g.world[out].position_y,
        );
        if g.world[enter].position_y == 0 {
            break;
        }
        if (g.world[enter].position_x, g.world[enter].position_y) != (x, y) {
            move_unit(g, s, enter, x, y)
        }
        made += 1;
    }
    made
}
