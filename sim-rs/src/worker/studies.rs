//! Paired unit, item and lineup experiments against sampled ranked boards.
use super::{
    anchors::{bare, clean, fight, offset, transfer},
    metrics::Options,
};
use crate::{
    data::data,
    enums::{Item, Pkm, Rarity, SpecialGameRule, UNHOLDABLE_ITEMS},
    game::{Game, data::game_data},
    models::player::{Side, Unit},
    policy::board_model::{Piece, board_known, board_value},
};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};
static ITEMS: LazyLock<Vec<&str>> = LazyLock::new(|| {
    game_data().config["ItemRecipe"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, v)| {
            v.as_array().is_some_and(|a| a.len() == 2)
                && Item::parse(k).is_some_and(|i| !UNHOLDABLE_ITEMS.contains(&i))
        })
        .map(|(k, _)| k.as_str())
        .collect()
});
static CATALOG: LazyLock<Vec<Pkm>> = LazyLock::new(|| {
    let gd = game_data();
    let mut mons = Pkm::ALL
        .into_iter()
        .filter(|n| {
            *n != Pkm::DEFAULT
                && gd
                    .pokemons
                    .get(n.as_str())
                    .is_some_and(|g| !g.additional && !g.regional)
                && data()
                    .pokemon_data
                    .get(n)
                    .is_some_and(|d| !matches!(d.rarity, Rarity::SPECIAL | Rarity::HATCH))
        })
        .collect::<Vec<_>>();
    mons.sort_by_key(|n| {
        let p = &data().pokemon_data[n];
        (
            gd.config["RarityCost"][p.rarity.as_str()].as_i64().unwrap(),
            p.stars as i64,
        )
    });
    mons
});
struct Draw(u32);
impl Draw {
    fn new(seed: i64, stage: u32, factor: u32) -> Self {
        Self(seed as u32 ^ stage.wrapping_mul(factor))
    }
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / 4294967296.
    }
    fn index(&mut self, n: usize) -> usize {
        (self.next() * n as f64) as usize
    }
}
fn stat(u: &Unit, k: &str, d: f64) -> f64 {
    u.stats
        .as_ref()
        .and_then(|v| v.get(k))
        .and_then(Value::as_f64)
        .unwrap_or(d)
}
fn round(n: f64) -> f64 {
    (n + 0.5).floor()
}
fn tenth(n: f64) -> f64 {
    round(n * 10.) / 10.
}
struct Study<'a> {
    pool: &'a [Side],
    mine: &'a Side,
    stage: u32,
    seed: i64,
    rule: Option<SpecialGameRule>,
    start: usize,
    field: Vec<usize>,
    clean: Side,
}
impl Study<'_> {
    fn opponent(&self, i: usize) -> &Side {
        &self.pool[(self.start + i * 5) % self.pool.len()]
    }
    fn play(
        &self,
        side: &Side,
        indices: std::ops::Range<usize>,
        strip: bool,
        strict: bool,
    ) -> Option<[f64; 4]> {
        let mut count = [0.; 4];
        for (index, i) in indices.enumerate() {
            let original = self.opponent(i);
            let stripped;
            let opponent = if strip {
                stripped = bare(original);
                &stripped
            } else {
                original
            };
            if let Some(r) = fight(
                side,
                opponent,
                self.stage,
                self.seed as i32 ^ (self.stage * 797 + index as u32 * 1337) as i32,
                index % 2 == 1,
                self.rule,
            ) {
                count[index / 2] += r.swing / 2.;
                count[2] += usize::from(r.win) as f64;
                count[3] += 1.;
            } else if strict {
                return None;
            }
        }
        Some(count)
    }
    fn rank(&self, k: &str) -> Vec<usize> {
        let mut order = self.field.clone();
        order.sort_by(|&a, &b| {
            stat(&self.mine.units[b], k, 0.).total_cmp(&stat(&self.mine.units[a], k, 0.))
        });
        order
    }
    fn item_effects(&self) -> Option<Value> {
        let open = self
            .field
            .iter()
            .copied()
            .filter(|&i| self.mine.units[i].items.len() < 3)
            .collect::<Vec<_>>();
        if open.is_empty() {
            return None;
        }
        let health = self.rank("maxHP");
        let attack = self.rank("atk");
        let base = self.play(&self.clean, 0..4, false, true)?;
        let mut draw = Draw::new(self.seed, self.stage, 2654435761);
        let mut rows = vec![];
        for _ in 0..16 {
            let n = open[draw.index(open.len())];
            let chosen = ITEMS[draw.index(ITEMS.len())];
            let u = &self.mine.units[n];
            if u.items.iter().any(|s| s == chosen) {
                continue;
            }
            let mut side = self.clean.clone();
            side.units[n].items.push(chosen.into());
            let Some(v) = self.play(&side, 0..4, false, true) else {
                continue;
            };
            rows.push(json!([
                chosen,
                u.name,
                u.stars.unwrap_or(1.),
                usize::from(stat(u, "range", 1.) > 1.),
                round(stat(u, "maxHP", 0.)),
                round(stat(u, "atk", 0.)),
                round(stat(u, "maxPP", 0.)),
                u.items.len(),
                health.iter().position(|v| *v == n),
                attack.iter().position(|v| *v == n),
                u.y,
                v[2] - base[2],
                tenth((v[0] + v[1] - base[0] - base[1]) / 2.)
            ]));
        }
        Some(
            json!({"baseWins":base[2],"baseSwing":tenth((base[0]+base[1])/2.),"units":self.field.len(),"rows":rows}),
        )
    }
    fn unit_effects(&self, g: &mut Game) -> Option<Value> {
        if self.field.len() < 3 {
            return None;
        }
        let eligible = CATALOG
            .iter()
            .filter(|n| {
                let d = &data().pokemon_data[n];
                d.stars >= 2. || matches!(d.rarity, Rarity::UNIQUE | Rarity::LEGENDARY)
            })
            .copied()
            .collect::<Vec<_>>();
        let mut draw = Draw::new(self.seed, self.stage, 40503);
        let base = self.play(&self.clean, 0..4, false, true)?;
        let before = super::stage::side_profile(g, &self.clean);
        let health = self.rank("maxHP");
        let mut rows = vec![];
        for _ in 0..16 {
            let i = self.field[draw.index(self.field.len())];
            let candidate = eligible[draw.index(eligible.len())];
            let d = &data().pokemon_data[&candidate];
            if self
                .field
                .iter()
                .any(|&n| self.mine.units[n].name == candidate.as_str())
            {
                continue;
            }
            let u = &self.mine.units[i];
            let Some((x, y)) = slot(&self.mine.units, i, d.range) else {
                continue;
            };
            let mut next = self.clean.clone();
            let v = &mut next.units[i];
            v.name = candidate.as_str().into();
            v.x = x;
            v.y = y;
            v.stars = Some(d.stars);
            let Some(v) = self.play(&next, 0..4, false, true) else {
                continue;
            };
            let after = super::stage::side_profile(g, &next);
            let old = &data().pokemon_data[&Pkm::parse(&u.name)?];
            rows.push(json!([
                candidate.as_str(),
                d.stars,
                d.rarity.as_str(),
                u.name,
                u.stars.unwrap_or(1.),
                old.rarity.as_str(),
                health.iter().position(|n| *n == i),
                u.items.len(),
                v[2] - base[2],
                tenth((v[0] + v[1] - base[0] - base[1]) / 2.),
                before["tiers"],
                after["tiers"],
                before["deepTraits"],
                after["deepTraits"]
            ]));
        }
        Some(json!({"baseWins":base[2],"units":self.field.len(),"rows":rows}))
    }
    fn context(&self) -> Option<Value> {
        if self.field.len() < 3 {
            return None;
        }
        let mut field = self.clean.clone();
        field.units.retain(|u| u.y > 0.);
        let bench = self
            .mine
            .units
            .iter()
            .filter(|u| {
                u.y == 0.
                    && !field.units.iter().any(|f| f.name == u.name)
                    && Pkm::parse(&u.name).is_some_and(|p| data().pokemon_data.contains_key(&p))
            })
            .collect::<Vec<_>>();
        let base = self.play(&field, 0..4, false, true)?;
        let mut draw = Draw::new(self.seed, self.stage, 69069);
        let propose = |draw: &mut Draw| {
            let i = draw.index(field.units.len());
            let u = &field.units[i];
            if draw.next() < 0.5 {
                let item = ITEMS[draw.index(ITEMS.len())];
                return (u.items.len() < 3 && !u.items.iter().any(|v| v == item))
                    .then(|| json!(["i", i, item]));
            }
            let n = CATALOG[draw.index(CATALOG.len())];
            if field.units.iter().any(|v| v.name == n.as_str()) {
                return None;
            }
            let d = &data().pokemon_data[&n];
            let (x, y) = slot(&field.units, i, d.range)?;
            Some(json!(["u", i, n.as_str(), d.stars, x, y]))
        };
        let delta = |s: &Side| {
            self.play(s, 0..4, false, true).map(|r| {
                [
                    tenth(r[0] - base[0]),
                    tenth(r[1] - base[1]),
                    tenth(r[2] - base[2]),
                ]
            })
        };
        let mut rows = vec![];
        for n in 0..8 {
            let a = propose(&mut draw);
            let b = (n < 4).then(|| propose(&mut draw)).flatten();
            let Some(a) = a else { continue };
            let one = edit(&field, &a);
            if !legal(&one) {
                continue;
            }
            if let Some(b) = b.filter(|b| b[1] != a[1]) {
                let two = edit(&field, &b);
                let both = edit(&one, &b);
                if legal(&two)
                    && legal(&both)
                    && let (Some(x), Some(y), Some(z)) = (delta(&one), delta(&two), delta(&both))
                {
                    rows.push(json!([[a, b], x, y, z]));
                }
            } else if let Some(x) = delta(&one) {
                rows.push(json!([[a], x]));
            }
        }
        let mut tried = HashSet::new();
        if !bench.is_empty() {
            for _ in 0..8 {
                let incoming = bench[draw.index(bench.len())];
                let i = draw.index(field.units.len());
                let range = data().pokemon_data[&Pkm::parse(&incoming.name)?].range;
                let Some((x, y)) = slot(&field.units, i, range) else {
                    continue;
                };
                if !tried.insert((i, &incoming.name)) {
                    continue;
                }
                let mut swap = json!(["s", i, incoming.name, incoming.stars.unwrap_or(1.), x, y]);
                swap.as_array_mut()
                    .unwrap()
                    .extend(incoming.items.iter().map(|s| json!(s)));
                let next = edit(&field, &swap);
                if legal(&next)
                    && let Some(d) = delta(&next)
                {
                    rows.push(json!([[swap], d]));
                }
            }
        }
        let board = field
            .units
            .iter()
            .map(|u| {
                let mut v = json!([u.name, u.stars.unwrap_or(1.), u.x, u.y]);
                v.as_array_mut()
                    .unwrap()
                    .extend(u.items.iter().map(|s| json!(s)));
                v
            })
            .collect::<Vec<_>>();
        let pieces = field
            .units
            .iter()
            .map(|u| Piece {
                name: u.name.clone(),
                stars: u.stars.unwrap_or(1.),
                x: u.x as i32,
                y: u.y as i32,
                items: u.items.clone(),
            })
            .collect::<Vec<_>>();
        let mut row = json!({"board":board,"base":[tenth(base[0]),tenth(base[1]),tenth(base[2])],"rows":rows});
        if board_known(&pieces) {
            row["value"] = json!(round(board_value(&pieces, self.stage as f64) * 1000.) / 1000.);
        }
        Some(row)
    }
    fn items(&self) -> Value {
        let mut draw = Draw::new(self.seed, self.stage, 2654435761);
        let mine = self
            .field
            .iter()
            .flat_map(|&i| self.clean.units[i].items.clone())
            .collect::<Vec<_>>();
        let shuffled = |draw: &mut Draw| {
            let mut items = mine.clone();
            crate::js::sort_short_by(&mut items, |_, _| draw.next() < 0.5);
            let mut side = self.clean.clone();
            for &i in &self.field {
                side.units[i].items.clear();
            }
            for item in items {
                let open = self
                    .field
                    .iter()
                    .copied()
                    .filter(|&i| {
                        side.units[i].items.len() < 3 && !side.units[i].items.contains(&item)
                    })
                    .collect::<Vec<_>>();
                if !open.is_empty() {
                    side.units[open[draw.index(open.len())]].items.push(item);
                }
            }
            side
        };
        let stacked = |kind: usize| {
            let mut side = self.clean.clone();
            let mut ids = self.field.clone();
            let rank = |i| {
                let u = &self.mine.units[i];
                match kind {
                    0 => stat(u, "atk", 0.) * stat(u, "range", 1.).max(1.),
                    1 => stat(u, "maxHP", 0.),
                    _ => u.stars.unwrap_or(1.),
                }
            };
            ids.sort_by(|&a, &b| rank(b).total_cmp(&rank(a)));
            for &i in &ids {
                side.units[i].items.clear();
            }
            for item in &mine {
                if let Some(&i) = ids.iter().find(|&&i| {
                    side.units[i].items.len() < 3 && !side.units[i].items.contains(item)
                }) {
                    side.units[i].items.push(item.clone());
                }
            }
            side
        };
        let mut candidates = vec![self.clean.clone()];
        candidates.extend((0..8).map(|_| shuffled(&mut draw)));
        candidates.extend((0..3).map(stacked));
        let best = candidates
            .iter()
            .enumerate()
            .map(|(i, c)| (i, self.play(c, 4..6, false, false).unwrap()[2]))
            .min_by(|a, b| b.1.total_cmp(&a.1))
            .unwrap()
            .0;
        let play = |s: &Side, strip| {
            let r = self.play(s, 0..4, strip, false).unwrap();
            json!({"wins":r[2],"fights":r[3]})
        };
        json!({"asPlayed":play(self.mine,false),"rebuilt":play(&self.clean,false),"bothWithoutItems":play(&bare(&self.clean),true),"humanWithoutItems":play(&self.clean,true),"craftWithoutItems":play(&bare(&self.clean),false),"shuffledPlacement":play(&shuffled(&mut draw),false),"stackedOnAttacker":play(&candidates[9],false),"stackedOnTank":play(&candidates[10],false),"searchedPlacement":play(&candidates[best],false),"humanItemSet":play(&transfer(&self.clean,self.opponent(6)),false),"census":self.field.iter().map(|&i|json!([self.clean.units[i].name,self.clean.units[i].items])).collect::<Vec<_>>()})
    }
}
fn legal(s: &Side) -> bool {
    let mut coords = HashSet::new();
    let mut names = HashSet::new();
    s.units
        .iter()
        .all(|u| coords.insert((u.x as i32, u.y as i32)) && names.insert(&u.name))
}
fn slot(units: &[Unit], i: usize, range: f64) -> Option<(f64, f64)> {
    let y = if range <= 1. { 3. } else { 1. };
    let u = &units[i];
    if u.y == y {
        return Some((u.x, y));
    }
    let x = [3, 4, 2, 5, 1, 6, 0, 7].into_iter().find(|&x| {
        !units
            .iter()
            .enumerate()
            .any(|(j, u)| i != j && u.x == x as f64 && u.y == y)
    })?;
    Some((x as f64, y))
}
fn edit(side: &Side, v: &Value) -> Side {
    let mut s = side.clone();
    let u = &mut s.units[v[1].as_u64().unwrap() as usize];
    let name = v[2].as_str().unwrap();
    if v[0] == "i" {
        u.items.push(name.into());
    } else {
        u.name = name.into();
        u.stars = v[3].as_f64();
        u.x = v[4].as_f64().unwrap();
        u.y = v[5].as_f64().unwrap();
        if v[0] == "s" {
            u.items = v.as_array().unwrap()[6..]
                .iter()
                .map(|s| s.as_str().unwrap().into())
                .collect();
        }
    }
    s
}
pub(super) fn capture(
    g: &mut Game,
    row: &mut Value,
    pool: &[Side],
    mine: &Side,
    stage: u32,
    seed: i64,
    opt: &Options,
) {
    if pool.len() < 8 {
        return;
    }
    let study = Study {
        pool,
        mine,
        stage,
        seed,
        rule: g.state.special_game_rule,
        start: offset(seed, stage),
        field: mine
            .units
            .iter()
            .enumerate()
            .filter_map(|(i, u)| (u.y > 0.).then_some(i))
            .collect(),
        clean: clean(mine),
    };
    if opt.context_effects
        && [10, 14, 18, 20, 22, 24, 26].contains(&stage)
        && let Some(v) = study.context()
    {
        row["context"] = v;
    }
    if opt.unit_effects
        && [14, 18, 22, 24].contains(&stage)
        && let Some(v) = study.unit_effects(g)
    {
        row["unitEffects"] = v;
    }
    if opt.item_effects
        && [14, 18, 22, 24].contains(&stage)
        && let Some(v) = study.item_effects()
    {
        row["effects"] = v;
    }
    if opt.item_study && [18, 20, 22, 24].contains(&stage) {
        row["items"] = study.items();
    }
}
