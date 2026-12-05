//! Resource value of a board: what its units and items cost to assemble.
//!
//! Units: shop cost of the rarity times the copies its star level takes (3 per star step); unique,
//! legendary and hatch units count their flat price. Items: components needed (a crafted item is 2).
//! Level: the number of fielded units. These are the same numbers for our boards and scraped human boards,
//! which carry no stage, so a board's value is how we place it on the game clock.
use crate::enums::{Item, Pkm, Rarity};

pub fn unit_value(p: Pkm) -> f64 {
    let Some(u) = crate::data::data().units.get(&p) else { return 0.0 };
    let cost = match u.rarity {
        Rarity::COMMON => 1.0,
        Rarity::UNCOMMON => 2.0,
        Rarity::RARE => 3.0,
        Rarity::EPIC => 4.0,
        Rarity::ULTRA => 5.0,
        Rarity::UNIQUE => return 10.0,
        Rarity::LEGENDARY => return 20.0,
        Rarity::HATCH => return 9.0,
        _ => return 1.0,
    };
    cost * 3f64.powf(u.stars.clamp(1.0, 3.0) - 1.0)
}

pub fn item_components(i: Item) -> f64 {
    if crate::enums::ITEM_COMPONENTS.contains(&i) {
        1.0
    } else if crate::enums::CRAFTABLE_ITEMS.contains(&i) {
        2.0
    } else {
        1.0
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct BoardValue {
    /// Gold value of the fielded units.
    pub units_gold: f64,
    /// Item components held by fielded units.
    pub item_comps: f64,
    /// Fielded units.
    pub n: usize,
    pub stars3: usize,
    pub stars2: usize,
}

pub fn value<'a>(units: impl IntoIterator<Item = (Pkm, &'a [Item])>) -> BoardValue {
    let mut v = BoardValue::default();
    for (p, items) in units {
        v.units_gold += unit_value(p);
        v.item_comps += items.iter().map(|&i| item_components(i)).sum::<f64>();
        v.n += 1;
        let st = crate::data::data().units.get(&p).map_or(1.0, |u| u.stars);
        v.stars3 += usize::from(st >= 3.0);
        v.stars2 += usize::from(st >= 2.0 && st < 3.0);
    }
    v
}

/// Value of a captured side (fielded units only).
pub fn side_value(side: &crate::models::player::Side) -> BoardValue {
    let parsed: Vec<(Pkm, Vec<Item>)> = side
        .units
        .iter()
        .filter(|u| u.y > 0.0)
        .filter_map(|u| Some((Pkm::parse(&u.name)?, u.items.iter().filter_map(|i| Item::parse(i)).collect())))
        .collect();
    value(parsed.iter().map(|(p, it)| (*p, it.as_slice())))
}

/// Value of a scraped board row (`units: [{name, items}]`).
pub fn row_value(row: &serde_json::Value) -> Option<BoardValue> {
    let mut parsed = Vec::new();
    for u in row["units"].as_array()? {
        let p = Pkm::parse(u["name"].as_str()?)?;
        let items: Vec<Item> = u["items"].as_array().map(|a| a.iter().filter_map(|i| i.as_str().and_then(Item::parse)).collect()).unwrap_or_default();
        parsed.push((p, items));
    }
    Some(value(parsed.iter().map(|(p, it)| (*p, it.as_slice()))))
}

struct MatchedRef {
    side: crate::models::player::Side,
    value: BoardValue,
    place: u64,
    elo: f64,
}

fn matched_refs() -> &'static Vec<MatchedRef> {
    static REFS: std::sync::OnceLock<Vec<MatchedRef>> = std::sync::OnceLock::new();
    REFS.get_or_init(|| {
        let path = std::env::var("PAC_MATCHED_REF").expect("PAC_MATCHED_K needs PAC_MATCHED_REF=<boards.json>");
        let p = std::path::Path::new(&path);
        let rows = crate::worker::batch_env::read_board_rows(p).unwrap_or_else(|e| panic!("PAC_MATCHED_REF: {e}"));
        rows.into_iter()
            .filter_map(|row| {
                let value = row_value(&row)?;
                let place = row["place"].as_u64().unwrap_or(1);
                let elo = row["elo"].as_f64().unwrap_or(0.0);
                let side = crate::worker::batch_env::sides_from_rows(vec![row], p, 0).ok()?.pop()?;
                Some(MatchedRef { side, value, place, elo })
            })
            .collect()
    })
}

/// Resource-matched eval: each of `k` reference human boards fights our board from the first stage at which our
/// fielded unit gold reached the human board's (both sides, 2 bouts). Unreached references are logged, not fought.
pub fn matched_eval(seed: i64, g_idx: usize, place: i32, sides: &[(i32, crate::models::player::Side)], k: usize) {
    use crate::trace::{FightCase, value_fight};
    use std::io::Write;
    let refs = matched_refs();
    if refs.is_empty() {
        return;
    }
    let vals: Vec<BoardValue> = sides.iter().map(|(_, s)| side_value(s)).collect();
    let peak = vals.iter().map(|v| v.units_gold).fold(0.0, f64::max);
    let mut lines = String::new();
    for j in 0..k {
        let r_idx = (g_idx * k + j).wrapping_mul(7919) % refs.len();
        let r = &refs[r_idx];
        let hit = vals.iter().position(|v| v.units_gold >= r.value.units_gold);
        let mut row = serde_json::json!({
            "seed": seed, "place": place, "ref": r_idx, "ref_place": r.place, "ref_elo": r.elo,
            "ref_gold": r.value.units_gold, "ref_items": r.value.item_comps, "ref_n": r.value.n,
            "our_peak_gold": peak, "reached": hit.is_some(),
        });
        if let Some(i) = hit {
            let (stage, ours) = &sides[i];
            let mut wins = 0.0;
            for red in [false, true] {
                let (blue, right) = if red { (&r.side, ours) } else { (ours, &r.side) };
                let case = FightCase {
                    id: "matched".into(),
                    seed: (seed * 100 + j as i64 * 2 + i64::from(red)) as f64,
                    stage: (*stage as f64).clamp(1.0, 40.0),
                    blue: blue.clone(),
                    red: right.clone(),
                    ghost: None,
                    pve: None,
                    rule: None,
                    tick_ms: Some(25.0),
                };
                wins += match (value_fight(&case, red).winner, red) {
                    ("blue", false) | ("red", true) => 1.0,
                    ("red", false) | ("blue", true) => 0.0,
                    _ => 0.5,
                };
            }
            row["stage"] = (*stage).into();
            row["our_gold"] = vals[i].units_gold.into();
            row["our_items"] = vals[i].item_comps.into();
            row["our_n"] = vals[i].n.into();
            row["wins"] = wins.into();
        }
        lines.push_str(&format!("{row}\n"));
    }
    if let Ok(path) = std::env::var("PAC_MATCHED_OUT") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = f.write_all(lines.as_bytes());
        }
    }
}

/// Gold value of the units `seat` has fielded (`position_y > 0`), read straight from the game.
pub fn fielded_gold(g: &crate::game::Game, seat: usize) -> f64 {
    let p = &g.world.players[seat];
    p.board.keys().iter().map(|id| &g.world[*id]).filter(|u| u.position_y > 0).map(|u| unit_value(u.name)).sum()
}

/// Potential-based board-value shaping weight (`PAC_VALUE_SHAPE`, 0 = off): each step earns
/// `w * (V_{t+1} - V_t) / 100` where `V` is the fielded unit gold, so an episode earns `w * V_final / 100`.
pub fn value_shape() -> f32 {
    static W: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var("PAC_VALUE_SHAPE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0))
}

/// Mid-game checkpoint potential config (`PAC_CKPT="wL,wU,wH,wG"`, empty = off; `PAC_CKPT_HOLD=1` keeps the
/// stage-`PAC_CKPT_TO` potential for the rest of the episode instead of returning it to 0).
pub struct Ckpt {
    pub w: [f32; 4],
    pub from: f64,
    pub to: f64,
    pub hold: bool,
}

pub fn ckpt() -> Option<&'static Ckpt> {
    static C: std::sync::OnceLock<Option<Ckpt>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let raw = std::env::var("PAC_CKPT").ok().filter(|v| !v.is_empty())?;
        let v: Vec<f32> = raw.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let f = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        (v.len() == 4).then(|| Ckpt {
            w: [v[0], v[1], v[2], v[3]],
            from: f("PAC_CKPT_FROM", 16.0),
            to: f("PAC_CKPT_TO", 20.0),
            hold: std::env::var("PAC_CKPT_HOLD").as_deref() == Ok("1"),
        })
    })
    .as_ref()
}

/// Raw checkpoint potential of `seat`: level 6→8 ramp, ULTRA/EPIC copies held (board and bench, 2★ = 3 copies)
/// capped at 9, life/100, and banked gold capped at the 50-gold interest cap.
pub fn ckpt_phi(g: &crate::game::Game, seat: usize, c: &Ckpt) -> f32 {
    let p = &g.world.players[seat];
    let level = ((p.level - 6.0) / 2.0).clamp(0.0, 1.0);
    let copies: f64 = p
        .board
        .keys()
        .iter()
        .map(|id| &g.world[*id])
        .filter(|u| crate::data::data().units.get(&u.name).is_some_and(|d| matches!(d.rarity, Rarity::ULTRA | Rarity::EPIC)))
        .map(|u| 3f64.powf((u.stars - 1.0).clamp(0.0, 2.0)))
        .sum();
    let parts = [level, (copies / 9.0).min(1.0), p.life.max(0.0) / 100.0, p.money.clamp(0.0, 50.0) / 50.0];
    parts.iter().zip(c.w).map(|(x, w)| *x as f32 * w).sum()
}
