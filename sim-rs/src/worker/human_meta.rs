//! Non-holdout 1450-1530 Elo human-meta prior loaded once from:
//! - full-match/benchmark/public-elite-boards.json
//! - full-match/benchmark/ladder-meta.json
//! - full-match/benchmark/elite-coach-lineups.json
//! Strictly never reads recorded-ranked-winners-256.json or holdout-public-elite-2026-11-23.json.
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

pub struct HumanMetaPrior {
    unit_scores: HashMap<String, f32>,
    item_scores: HashMap<String, f32>,
    bis_scores: HashMap<(String, String), f32>,
    pair_scores: HashMap<(String, String), f32>,
}

static PRIOR: OnceLock<HumanMetaPrior> = OnceLock::new();

pub fn human_meta_prior() -> &'static HumanMetaPrior {
    PRIOR.get_or_init(HumanMetaPrior::load_default)
}

fn find_bench_file(name: &str) -> Option<std::path::PathBuf> {
    let candidates = [
        format!("full-match/benchmark/{name}"),
        format!("/workspace/pokemon/full-match/benchmark/{name}"),
        format!("/home/user/pac_boat_stage/{name}"),
    ];
    for c in candidates {
        let p = Path::new(&c);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }
    None
}

impl HumanMetaPrior {
    fn load_default() -> Self {
        let mut unit_scores: HashMap<String, f32> = HashMap::new();
        let mut item_scores: HashMap<String, f32> = HashMap::new();
        let mut bis_scores: HashMap<(String, String), f32> = HashMap::new();
        let mut pair_counts: HashMap<(String, String), f32> = HashMap::new();
        let mut unit_elite_counts: HashMap<String, f32> = HashMap::new();
        let mut total_boards = 0.0f32;

        // 1. Load ladder-meta.json (unit rank + top-4 BiS items + item rank)
        if let Some(path) = find_bench_file("ladder-meta.json") {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(val) = serde_json::from_str::<Value>(&text) {
                    if let Some(items) = val.get("items").and_then(|v| v.as_object()) {
                        for (iname, info) in items {
                            let rank = info.get("rank").and_then(|v| v.as_f64()).unwrap_or(4.5) as f32;
                            let sc = ((8.0 - rank) / 7.0).clamp(0.0, 1.0);
                            item_scores.insert(iname.to_ascii_uppercase(), sc);
                        }
                    }
                    if let Some(pkms) = val.get("pokemons").and_then(|v| v.as_object()) {
                        for (uname, info) in pkms {
                            let u = uname.to_ascii_uppercase();
                            let rank = info.get("rank").and_then(|v| v.as_f64()).unwrap_or(4.5) as f32;
                            let sc = ((8.0 - rank) / 7.0).clamp(0.0, 1.0);
                            unit_scores.insert(u.clone(), sc);
                            if let Some(bis_list) = info.get("items").and_then(|v| v.as_array()) {
                                for (idx, it_val) in bis_list.iter().enumerate() {
                                    if let Some(it) = it_val.as_str() {
                                        let w = (1.0 - idx as f32 * 0.15).max(0.4);
                                        bis_scores.insert((u.clone(), it.to_ascii_uppercase()), w);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Load public-elite-boards.json + elite-coach-lineups.json (non-holdout 1450-1530 Elo boards)
        for fname in ["public-elite-boards.json", "elite-coach-lineups.json"] {
            let Some(path) = find_bench_file(fname) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(Value::Array(boards)) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            for b in boards {
                let place = b.get("place").and_then(|v| v.as_f64()).unwrap_or(4.0) as f32;
                let bw = if place <= 1.5 { 1.5 } else if place <= 2.5 { 1.2 } else { 0.8 };
                let Some(units) = b.get("units").and_then(|v| v.as_array()) else {
                    continue;
                };
                total_boards += bw;
                let mut names: Vec<String> = Vec::with_capacity(units.len());
                for u in units {
                    let Some(n) = u.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let uname = n.to_ascii_uppercase();
                    *unit_elite_counts.entry(uname.clone()).or_insert(0.0) += bw;
                    if let Some(items) = u.get("items").and_then(|v| v.as_array()) {
                        for it_v in items {
                            if let Some(it) = it_v.as_str() {
                                let k = (uname.clone(), it.to_ascii_uppercase());
                                let e = bis_scores.entry(k).or_insert(0.0);
                                *e = (*e + 0.12 * bw).min(1.0);
                            }
                        }
                    }
                    names.push(uname);
                }
                names.sort();
                names.dedup();
                for i in 0..names.len() {
                    for j in (i + 1)..names.len() {
                        let k = (names[i].clone(), names[j].clone());
                        *pair_counts.entry(k).or_insert(0.0) += bw;
                    }
                }
            }
        }

        // Blend elite board frequency into unit_scores and normalize pair_scores
        let max_uc = unit_elite_counts.values().copied().fold(1.0f32, f32::max);
        for (u, cnt) in &unit_elite_counts {
            let freq = (cnt / max_uc).sqrt();
            let entry = unit_scores.entry(u.clone()).or_insert(0.5);
            *entry = (0.55 * *entry + 0.45 * freq).clamp(0.0, 1.0);
        }
        let denom = (total_boards * 0.08).max(1.0);
        let mut pair_scores: HashMap<(String, String), f32> = HashMap::with_capacity(pair_counts.len());
        for (k, c) in pair_counts {
            pair_scores.insert(k, (c / denom).clamp(0.0, 1.0));
        }

        Self {
            unit_scores,
            item_scores,
            bis_scores,
            pair_scores,
        }
    }

    #[inline]
    pub fn unit_score(&self, name: &str) -> f32 {
        self.unit_scores
            .get(&name.to_ascii_uppercase())
            .copied()
            .unwrap_or(0.35)
    }

    #[inline]
    pub fn pair_synergy(&self, a: &str, b: &str) -> f32 {
        let ua = a.to_ascii_uppercase();
        let ub = b.to_ascii_uppercase();
        let k = if ua <= ub { (ua, ub) } else { (ub, ua) };
        self.pair_scores.get(&k).copied().unwrap_or(0.0)
    }

    #[inline]
    pub fn bis_item_score(&self, unit: &str, item: &str) -> f32 {
        let u = unit.to_ascii_uppercase();
        let it = item.to_ascii_uppercase();
        if let Some(&s) = self.bis_scores.get(&(u, it.clone())) {
            return s;
        }
        0.35 * self.item_scores.get(&it).copied().unwrap_or(0.4)
    }
}

static ELITE_SAMPLES: OnceLock<Vec<crate::models::player::Side>> = OnceLock::new();

pub fn public_elite_sample_boards() -> &'static [crate::models::player::Side] {
    ELITE_SAMPLES.get_or_init(|| {
        let Some(path) = find_bench_file("public-elite-boards.json") else {
            return Vec::new();
        };
        let Ok(all) = crate::worker::batch_env::load_elite_boards(&path, 2) else {
            return Vec::new();
        };
        if all.len() <= 16 {
            return all;
        }
        let step = (all.len() / 16).max(1);
        all.into_iter().step_by(step).take(16).collect()
    })
}
