use pac_sim::models::player::Side;
use pac_sim::trace::{FightCase, value_fight};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn read_rows(path: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let t = text.trim_start();
    if t.starts_with('[') {
        serde_json::from_str::<Vec<Value>>(t).unwrap()
    } else {
        t.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
    }
}

fn heuristic_place(units: &[Value]) -> Vec<Value> {
    let mut roster: Vec<(f64, bool, usize, &Value)> = units
        .iter()
        .enumerate()
        .filter(|(_, u)| u["y"].as_f64().map(|y| y > 0.0).unwrap_or(true))
        .map(|(i, u)| {
            let p = pac_sim::enums::Pkm::parse(u["name"].as_str().unwrap()).unwrap();
            let m = &pac_sim::data::data().units[&p];
            (m.max_hp, m.range <= 1.0, i, u)
        })
        .collect();
    roster.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut counters = [0usize; 4];
    let columns = [3, 4, 2, 5, 1, 6, 0, 7];
    let mut team = Vec::new();
    for (_, front, id, u) in roster {
        let y = if front { 3 } else { 1 };
        let k = counters[y];
        counters[y] += 1;
        let mut unit = u.clone();
        unit["id"] = id.to_string().into();
        unit["x"] = columns[k % 8].into();
        unit["y"] = (if k >= 8 { 2 } else { y }).into();
        team.push(unit);
    }
    team
}

fn to_side(row: &Value, i: usize, heur: bool, strip: bool, mirror: bool) -> Option<Side> {
    let units = row["units"].as_array()?;
    let has_pos = units.iter().all(|u| u["x"].is_number() && u["y"].is_number());
    let mut team: Vec<Value> = if heur || !has_pos {
        heuristic_place(units)
    } else {
        units.iter().enumerate().map(|(k, u)| {
            let mut u = u.clone();
            if !u["id"].is_string() { u["id"] = k.to_string().into(); }
            u
        }).collect()
    };
    for u in team.iter_mut() {
        if strip {
            let o = u.as_object_mut().unwrap();
            for k in ["stats", "values", "types", "skill", "passive", "stars"] {
                o.remove(k);
            }
        }
        if mirror && u["y"].as_f64().unwrap_or(0.0) > 0.0 {
            u["x"] = (7.0 - u["x"].as_f64().unwrap()).into();
        }
        for k in ["stats", "values", "types", "skill", "passive", "stars"] {
            if u.get(k).map(|v| v.is_null()).unwrap_or(false) {
                u.as_object_mut().unwrap().remove(k);
            }
        }
    }
    let active = team.iter().filter(|u| u["y"].as_f64().unwrap_or(0.0) > 0.0).count();
    if active == 0 {
        return None;
    }
    let mut side = serde_json::json!({
        "name": format!("b{i}"),
        "elo": row["elo"].as_f64().unwrap_or(1400.0),
        "units": team,
        "items": if strip { serde_json::json!([]) } else { row.get("bag").cloned().unwrap_or(serde_json::json!([])) },
        "level": row["level"].as_f64().unwrap_or(active as f64),
    });
    if !strip {
        if let Some(b) = row.get("bonuses").filter(|b| b.is_array()) {
            side["bonuses"] = b.clone();
        }
    }
    serde_json::from_value(side).map_err(|e| eprintln!("row {i}: {e}")).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (mut a, mut b) = (String::new(), String::new());
    let (mut bouts, mut threads, mut stage_override) = (8usize, 8usize, None::<f64>);
    let (mut heur_a, mut heur_b, mut strip_a, mut mirror_a, mut mirror_b, mut skip_same) = (false, false, false, false, false, false);
    let mut per_board: Option<String> = None;
    let mut seed0: i64 = 910_001;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--a" => { i += 1; a = args[i].clone(); }
            "--b" => { i += 1; b = args[i].clone(); }
            "--bouts" => { i += 1; bouts = args[i].parse().unwrap(); }
            "--threads" => { i += 1; threads = args[i].parse().unwrap(); }
            "--stage" => { i += 1; stage_override = Some(args[i].parse().unwrap()); }
            "--seed" => { i += 1; seed0 = args[i].parse().unwrap(); }
            "--heur-a" => heur_a = true,
            "--heur-b" => heur_b = true,
            "--strip-a" => strip_a = true,
            "--mirror-a" => mirror_a = true,
            "--mirror-b" => mirror_b = true,
            "--skip-same" => skip_same = true,
            "--per-board" => { i += 1; per_board = Some(args[i].clone()); }
            o => panic!("unknown arg {o}"),
        }
        i += 1;
    }
    let ra = read_rows(&a);
    let rb = read_rows(&b);
    let sa: Vec<(usize, Side, f64)> = ra.iter().enumerate().filter_map(|(k, r)| {
        let st = stage_override.unwrap_or_else(|| r["stage"].as_f64().unwrap_or(30.0)).clamp(20.0, 36.0);
        to_side(r, k, heur_a, strip_a, mirror_a).map(|s| (k, s, st))
    }).collect();
    let sb: Vec<Side> = rb.iter().enumerate().filter_map(|(k, r)| to_side(r, k, heur_b, false, mirror_b)).collect();
    let nb = sb.len();
    let sa = Arc::new(sa);
    let sb = Arc::new(sb);
    let next = Arc::new(AtomicUsize::new(0));
    let mut hs = Vec::new();
    for _ in 0..threads {
        let (sa, sb, next) = (sa.clone(), sb.clone(), next.clone());
        hs.push(std::thread::spawn(move || {
            let mut out = Vec::new();
            loop {
                let gi = next.fetch_add(1, Ordering::Relaxed);
                if gi >= sa.len() { break; }
                let (row_idx, hero, stage) = &sa[gi];
                let (mut w, mut d, mut n) = (0.0f64, 0.0f64, 0usize);
                let mut k = 0usize;
                let mut j = 0usize;
                while k < bouts && j < bouts * 2 + 2 {
                    let r_idx = (gi * bouts + j) % nb;
                    j += 1;
                    if skip_same && r_idx == *row_idx { continue; }
                    k += 1;
                    let refs = &sb[r_idx];
                    for &red in &[false, true] {
                        let (blue, rr) = if red { (refs, hero) } else { (hero, refs) };
                        let case = FightCase {
                            id: "lab".into(),
                            seed: (seed0 + (gi * 100 + k) as i64 + if red { 1 } else { 0 }) as f64,
                            stage: *stage,
                            blue: blue.clone(),
                            red: rr.clone(),
                            ghost: None, pve: None, rule: None, tick_ms: Some(25.0),
                        };
                        let res = value_fight(&case, red);
                        let (ww, dd) = match (res.winner, red) {
                            ("blue", false) => (1.0, res.round_damage[0]),
                            ("red", true) => (1.0, res.round_damage[1]),
                            ("red", false) => (0.0, -res.round_damage[1]),
                            ("blue", true) => (0.0, -res.round_damage[0]),
                            _ => (0.5, -(stage / 2.0).ceil()),
                        };
                        w += ww; d += dd; n += 1;
                    }
                }
                out.push((*row_idx, w, d, n));
            }
            out
        }));
    }
    let mut all: Vec<(usize, f64, f64, usize)> = hs.into_iter().flat_map(|h| h.join().unwrap()).collect();
    all.sort_by_key(|r| r.0);
    let (w, d, n): (f64, f64, usize) = all.iter().fold((0.0, 0.0, 0), |acc, r| (acc.0 + r.1, acc.1 + r.2, acc.2 + r.3));
    let p = w / n.max(1) as f64;
    let z = 1.96f64;
    let nn = n as f64;
    let c = (p + z * z / (2.0 * nn)) / (1.0 + z * z / nn);
    let h = z * ((p * (1.0 - p) / nn + z * z / (4.0 * nn * nn)).sqrt()) / (1.0 + z * z / nn);
    println!("LAB a={} b={} boards={} refs={} bouts={} wr={:.1}% ci={:.1}-{:.1}% mean_dmg={:.2}", a, b, all.len(), nb, n, p * 100.0, (c - h) * 100.0, (c + h) * 100.0, d / nn.max(1.0));
    if let Some(pb) = per_board {
        let lines: Vec<String> = all.iter().map(|r| serde_json::json!({"row": r.0, "w": r.1, "dmg": r.2, "n": r.3}).to_string()).collect();
        std::fs::write(pb, lines.join("\n")).unwrap();
    }
}
