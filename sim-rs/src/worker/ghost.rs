//! Ghost lobbies: opponents are PAC bots replaying stage-scaled versions of scraped human final boards.
//!
//! `PAC_GHOST=<boards.json>` turns them on. Each lobby (with probability `PAC_GHOST_FRAC`, default 1)
//! seats up to `PAC_GHOST_SEATS` (default 7) bots next to the hero. Each bot gets one human final board,
//! drawn from the file with every holdout board removed, and shows a scaled version of it every round:
//! the unit count follows the level curve, units sit at the star tier the stage allows, and the board
//! carries the share of its items the stage allows. Bots take damage and are eliminated by the game.
use crate::enums::{Item, Pkm, Rarity};
use crate::game::side::bots::BotStep;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Highest stage a schedule describes; later stages use the last entry.
pub const MAX_STAGE: usize = 50;

#[derive(Clone, Debug)]
pub struct GhostBoard {
    pub units: Vec<(Pkm, Vec<Item>)>,
    pub place: u8,
}

/// Per-stage budget of a top-4 board. Index = stage level.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Schedule {
    /// Units fielded.
    pub level: Vec<f32>,
    /// Share of units that can evolve and sit at 2 stars or more.
    pub frac2: Vec<f32>,
    /// Share of units that can reach 3 stars and sit there.
    pub frac3: Vec<f32>,
    /// Share of the final board's items carried.
    pub items: Vec<f32>,
    /// Ghost stage = real stage + shift (positive = stronger ghosts).
    #[serde(default)]
    pub shift: i32,
}

impl Schedule {
    fn at(v: &[f32], stage: i32) -> f32 {
        let i = (stage.max(0) as usize).min(v.len().saturating_sub(1));
        v.get(i).copied().unwrap_or(0.0)
    }
}

impl Default for Schedule {
    /// Measured on s2_v2_snap120's top-4 finishes in craft-v11 lobbies (see `rollout_net --mode ghost-calib`).
    fn default() -> Self {
        serde_json::from_str(include_str!("ghost_schedule.json")).expect("ghost_schedule.json parses")
    }
}

pub struct GhostCfg {
    pub boards: Vec<GhostBoard>,
    /// Board indices by finishing place (1..=8).
    pub by_place: Vec<Vec<usize>>,
    /// `PAC_GHOST_STRATIFY=1`: one ghost per finishing place, like a human lobby.
    pub stratify: bool,
    pub schedule: Schedule,
    pub frac: f64,
    pub seats: usize,
}

pub fn config() -> Option<&'static GhostCfg> {
    static CFG: OnceLock<Option<GhostCfg>> = OnceLock::new();
    CFG.get_or_init(|| {
        let path = std::env::var("PAC_GHOST").ok().filter(|p| !p.is_empty())?;
        let boards = load(std::path::Path::new(&path)).unwrap_or_else(|e| panic!("PAC_GHOST {path}: {e}"));
        let schedule = schedule_from_env();
        let frac = std::env::var("PAC_GHOST_FRAC").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let seats = std::env::var("PAC_GHOST_SEATS").ok().and_then(|v| v.parse().ok()).unwrap_or(7usize).min(7);
        let mut by_place = vec![Vec::new(); 9];
        for (i, b) in boards.iter().enumerate() {
            by_place[b.place as usize].push(i);
        }
        let stratify = std::env::var("PAC_GHOST_STRATIFY").as_deref() == Ok("1");
        Some(GhostCfg { boards, by_place, schedule, frac, seats, stratify })
    })
    .as_ref()
}

/// `PAC_GHOST_SCHEDULE` (a JSON file) or the measured default, with `PAC_GHOST_SHIFT` applied.
pub fn schedule_from_env() -> Schedule {
    let mut schedule: Schedule = match std::env::var("PAC_GHOST_SCHEDULE").ok().filter(|p| !p.is_empty()) {
        Some(p) => serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("PAC_GHOST_SCHEDULE {p}: {e}")))
            .unwrap_or_else(|e| panic!("PAC_GHOST_SCHEDULE {p}: {e}")),
        None => Schedule::default(),
    };
    if let Some(s) = std::env::var("PAC_GHOST_SHIFT").ok().and_then(|v| v.parse().ok()) {
        schedule.shift = s;
    }
    schedule
}

/// Training boards only: every holdout board is dropped by content before parsing.
pub fn load(path: &std::path::Path) -> Result<Vec<GhostBoard>, String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let rows = crate::worker::holdout_guard::strip_holdout(rows);
    let mut out = Vec::new();
    'row: for row in rows {
        let Some(units) = row["units"].as_array() else { continue };
        if !(5..=10).contains(&units.len()) {
            continue;
        }
        let mut board = Vec::with_capacity(units.len());
        for u in units {
            let Some(p) = u["name"].as_str().and_then(Pkm::parse) else { continue 'row };
            if !crate::data::data().units.contains_key(&p) {
                continue 'row;
            }
            let mut items = Vec::new();
            for it in u["items"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let Some(i) = it.as_str().and_then(Item::parse) else { continue 'row };
                items.push(i);
            }
            board.push((p, items));
        }
        let place = row["place"].as_u64().or_else(|| row["placement"].as_u64()).unwrap_or(1).clamp(1, 8) as u8;
        out.push(GhostBoard { units: board, place });
    }
    if out.is_empty() {
        return Err(format!("no usable boards in {}", path.display()));
    }
    Ok(out)
}

fn previous_forms() -> &'static HashMap<Pkm, Pkm> {
    static PREV: OnceLock<HashMap<Pkm, Pkm>> = OnceLock::new();
    PREV.get_or_init(|| {
        let mut prev = HashMap::new();
        let units = &crate::data::data().units;
        let mut names: Vec<&Pkm> = units.keys().collect();
        names.sort_by_key(|p| p.as_str());
        for name in names {
            let u = &units[name];
            for &e in u.evolutions.iter().chain(std::iter::once(&u.evolution)) {
                if e != Pkm::DEFAULT && e != *name && units.get(&e).is_some_and(|d| d.stars > u.stars) {
                    prev.entry(e).or_insert(*name);
                }
            }
        }
        prev
    })
}

fn stars(p: Pkm) -> u8 {
    crate::data::data().units.get(&p).map_or(1, |u| u.stars.round().clamp(1.0, 3.0) as u8)
}

/// The form of `p` at no more than `tier` stars (the base form when the family starts higher).
fn downgrade(p: Pkm, tier: u8) -> Pkm {
    let prev = previous_forms();
    let mut cur = p;
    while stars(cur) > tier {
        match prev.get(&cur) {
            Some(&q) => cur = q,
            None => break,
        }
    }
    cur
}

fn rarity_rank(p: Pkm) -> u8 {
    match crate::data::data().units.get(&p).map(|u| u.rarity) {
        Some(Rarity::COMMON) => 0,
        Some(Rarity::UNCOMMON) => 1,
        Some(Rarity::RARE) => 2,
        Some(Rarity::EPIC) => 3,
        Some(Rarity::ULTRA) => 4,
        Some(Rarity::UNIQUE) => 5,
        Some(Rarity::LEGENDARY) => 6,
        _ => 3,
    }
}

/// The board a ghost of `board` fields at `stage`, as (name, items) before positioning.
pub fn scaled(board: &GhostBoard, schedule: &Schedule, stage: i32) -> Vec<(Pkm, Vec<Item>)> {
    let st = stage + schedule.shift;
    let n_final = board.units.len();
    let n = (Schedule::at(&schedule.level, st).round() as usize).clamp(1, n_final);
    // Cheaper units first: an early board is the low-cost part of the final composition; ties keep carries.
    let mut order: Vec<usize> = (0..n_final).collect();
    order.sort_by_key(|&i| (rarity_rank(board.units[i].0), std::cmp::Reverse(board.units[i].1.len()), i));
    let mut kept: Vec<usize> = order[..n].to_vec();
    // Carries (most items) evolve first.
    kept.sort_by_key(|&i| (std::cmp::Reverse(board.units[i].1.len()), std::cmp::Reverse(stars(board.units[i].0)), i));
    let can2: Vec<usize> = kept.iter().copied().filter(|&i| stars(board.units[i].0) >= 2).collect();
    let can3: Vec<usize> = kept.iter().copied().filter(|&i| stars(board.units[i].0) >= 3).collect();
    let n2 = (Schedule::at(&schedule.frac2, st) * can2.len() as f32).round() as usize;
    let n3 = (Schedule::at(&schedule.frac3, st) * can3.len() as f32).round() as usize;
    let mut tier: HashMap<usize, u8> = kept.iter().map(|&i| (i, 1u8)).collect();
    for &i in can2.iter().take(n2) {
        tier.insert(i, 2);
    }
    for &i in can3.iter().take(n3) {
        tier.insert(i, 3);
    }
    let total_items: usize = kept.iter().map(|&i| board.units[i].1.len()).sum();
    let mut budget = (Schedule::at(&schedule.items, st) * total_items as f32).round() as usize;
    let mut out = Vec::with_capacity(kept.len());
    for &i in &kept {
        let (p, items) = &board.units[i];
        let take = budget.min(items.len());
        budget -= take;
        out.push((downgrade(*p, tier[&i]), items[..take].to_vec()));
    }
    out
}

/// Positions as `load_elite_boards` does: melee in the front row, ranged in the back, tankiest centred.
fn place_units(units: Vec<(Pkm, Vec<Item>)>) -> Vec<(Pkm, i32, i32, Vec<Item>)> {
    let data = &crate::data::data().units;
    let mut roster: Vec<(f64, bool, Pkm, Vec<Item>)> = units
        .into_iter()
        .map(|(p, it)| {
            let m = &data[&p];
            (m.max_hp, m.range <= 1.0, p, it)
        })
        .collect();
    roster.sort_by(|a, b| b.0.total_cmp(&a.0));
    let columns = [3, 4, 2, 5, 1, 6, 0, 7];
    let mut counters = [0usize; 4];
    roster
        .into_iter()
        .map(|(_, front, p, it)| {
            let y = if front { 3 } else { 1 };
            let k = counters[y];
            counters[y] += 1;
            (p, columns[k % 8], if k >= 8 { 2 } else { y as i32 }, it)
        })
        .collect()
}

/// One bot step per round: step k is the board for stage k + 1.
pub fn steps(board: &GhostBoard, schedule: &Schedule) -> Vec<BotStep> {
    (1..=MAX_STAGE as i32)
        .map(|stage| BotStep::new(place_units(scaled(board, schedule, stage)), if stage == 1 { 0.0 } else { 1.0 }))
        .collect()
}

/// A ghost's board at `stage` as a `Side`, for board_lab-style fights.
pub fn side_of(board: &GhostBoard, schedule: &Schedule, stage: i32) -> crate::models::player::Side {
    let units: Vec<serde_json::Value> = place_units(scaled(board, schedule, stage))
        .into_iter()
        .enumerate()
        .map(|(id, (p, x, y, items))| {
            serde_json::json!({"id": id.to_string(), "name": p.as_str(), "x": x, "y": y,
                "items": items.iter().map(|i| i.as_str()).collect::<Vec<_>>()})
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "name": "ghost", "elo": 1400.0, "units": units, "items": [], "level": units.len(),
    }))
    .expect("ghost side")
}

/// Deterministic per-lobby choice: whether the lobby is a ghost lobby, and which board each ghost seat gets.
pub fn draw(cfg: &GhostCfg, seed: i64, hero: usize) -> Option<Vec<(usize, usize)>> {
    let mut h = (seed as u64) ^ 0x6a09_e667_f3bc_c908;
    let mut next = || {
        h ^= h << 13;
        h ^= h >> 7;
        h ^= h << 17;
        h
    };
    next();
    if (next() % 1_000_000) as f64 / 1_000_000.0 >= cfg.frac {
        return None;
    }
    let others: Vec<usize> = (0..8).filter(|&s| s != hero).collect();
    let seats = &others[others.len() - cfg.seats..];
    if cfg.stratify {
        // A human lobby: one board per finishing place, with one place left for the hero.
        let skip = (next() % 8) as u8 + 1;
        let mut places: Vec<u8> = (1..=8).filter(|&p| p != skip).collect();
        let mut out = Vec::with_capacity(seats.len());
        for &s in seats {
            let p = places.remove(0);
            let pool = &cfg.by_place[p as usize];
            let b = if pool.is_empty() { (next() % cfg.boards.len() as u64) as usize } else { pool[(next() % pool.len() as u64) as usize] };
            out.push((s, b));
        }
        return Some(out);
    }
    Some(seats.iter().map(|&s| (s, (next() % cfg.boards.len() as u64) as usize)).collect())
}

fn family_max_stars(p: Pkm) -> u8 {
    let units = &crate::data::data().units;
    let mut cur = p;
    let mut best = stars(p);
    for _ in 0..4 {
        match units.get(&cur).map(|u| u.evolution) {
            Some(e) if e != Pkm::DEFAULT && e != cur => {
                cur = e;
                best = best.max(stars(e));
            }
            _ => break,
        }
    }
    best
}

fn calib_pool() -> Option<&'static Vec<GhostBoard>> {
    static POOL: OnceLock<Option<Vec<GhostBoard>>> = OnceLock::new();
    POOL.get_or_init(|| {
        let path = std::env::var("PAC_GHOST_CALIB_POOL").ok().filter(|p| !p.is_empty())?;
        Some(load(std::path::Path::new(&path)).unwrap_or_else(|e| panic!("PAC_GHOST_CALIB_POOL {path}: {e}")))
    })
    .as_ref()
}

/// Calibration row for the hero's fielded board at `stage`: size, star tiers, full items, and its win rate
/// against `k` ghosts of that stage drawn from `PAC_GHOST_CALIB_POOL` (both sides of the board).
pub fn calib_row(g: &crate::game::Game, seat: usize, stage: i32, seed: i64, k: usize, counts: (u32, u32)) -> serde_json::Value {
    use crate::trace::{FightCase, value_fight};
    let mut side = crate::policy::tactics::capture_side(g, seat);
    side.units.retain(|u| u.y > 0.0);
    let (mut n2, mut n3, mut can2, mut can3, mut items) = (0, 0, 0, 0, 0usize);
    for u in &side.units {
        let st = u.stars.unwrap_or(1.0).round() as u8;
        let fam = Pkm::parse(&u.name).map_or(st, family_max_stars);
        can2 += usize::from(fam >= 2);
        can3 += usize::from(fam >= 3);
        n2 += usize::from(fam >= 2 && st >= 2);
        n3 += usize::from(fam >= 3 && st >= 3);
        items += u
            .items
            .iter()
            .filter(|i| Item::parse(i).is_some_and(|it| !crate::enums::ITEM_COMPONENTS.contains(&it)))
            .count();
    }
    let mut wr = serde_json::Value::Null;
    if let (Some(pool), true) = (calib_pool(), !side.units.is_empty()) {
        let schedule = schedule_from_env();
        let mut wins = 0.0;
        let mut n = 0.0;
        for j in 0..k {
            let b = &pool[((seed as usize).wrapping_mul(31) + stage as usize * 7 + j * 101) % pool.len()];
            let gs = side_of(b, &schedule, stage);
            let red = j % 2 == 1;
            let (blue, right) = if red { (&gs, &side) } else { (&side, &gs) };
            let case = FightCase {
                id: "ghost-calib".into(),
                seed: (seed * 1000 + stage as i64 * 10 + j as i64) as f64,
                stage: stage as f64,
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
            n += 1.0;
        }
        wr = serde_json::json!(wins / n);
    }
    let bv = crate::worker::resources::side_value(&side);
    let p = &g.world.players[seat];
    let all_side = crate::policy::tactics::capture_side(g, seat);
    let item_names: Vec<&String> = side.units.iter().flat_map(|u| u.items.iter()).collect();
    let bench_items: Vec<&String> = all_side.units.iter().filter(|u| u.y <= 0.0).flat_map(|u| u.items.iter()).collect();
    let inv_items: Vec<String> = p.items.iter().map(|i| format!("{i:?}")).collect();
    serde_json::json!({"stage": stage, "n": side.units.len(), "n2": n2, "n3": n3, "can2": can2, "can3": can3, "items": items, "ghost_wr": wr,
        "units_gold": bv.units_gold, "item_comps": bv.item_comps, "level": p.level, "money": p.money, "life": p.life, "streak": p.streak,
        "earned": p.total_money_earned, "exp": p.experience, "time": g.state.time, "rolls": counts.0, "xp_buys": counts.1,
        "item_names": item_names, "units": side.units.iter().map(|u| (u.name.as_str(), u.stars.unwrap_or(1.0))).collect::<Vec<_>>(),
        "bench_units": all_side.units.iter().filter(|u| u.y <= 0.0).map(|u| (u.name.as_str(), u.stars.unwrap_or(1.0))).collect::<Vec<_>>(), "bench_items": bench_items, "inv_items": inv_items,
        "bench_gold": crate::policy::tactics::capture_side(g, seat).units.iter().filter(|u| u.y <= 0.0)
            .filter_map(|u| Pkm::parse(&u.name)).map(crate::worker::resources::unit_value).sum::<f64>()})
}
