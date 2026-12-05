//! Keeps the frozen holdouts out of every training input and prior.
//!
//! `recorded-ranked-winners-256.json`, `holdout-public-elite-2026-11-23.json` and the leaderboard holdout
//! `holdout-leaderboard-2026-11-26.json` (1,000 ranked boards, every placement, Elo ≥ 1200, played after every
//! older fixture; built by full-match/build-leaderboard-datasets.py) are compiled into the binary, so
//! the guard holds wherever the worker runs. Any board whose content (unit names plus item multiset) matches a
//! holdout board is dropped before it reaches human_meta, elite search or the elite-board reward bonus. Public
//! records carry no lobby id, so content is the only reliable identity.
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

const HOLDOUTS: [&str; 3] = [
    include_str!("../../../full-match/benchmark/recorded-ranked-winners-256.json"),
    include_str!("../../../full-match/benchmark/holdout-public-elite-2026-11-23.json"),
    include_str!("../../../full-match/benchmark/holdout-leaderboard-2026-11-26.json"),
];

pub type BoardKey = Vec<(String, Vec<String>)>;

pub fn board_key(row: &Value) -> Option<BoardKey> {
    let mut key: BoardKey = row["units"]
        .as_array()?
        .iter()
        .map(|u| {
            let mut items: Vec<String> = u["items"]
                .as_array()
                .map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_ascii_uppercase)).collect())
                .unwrap_or_default();
            items.sort();
            (u["name"].as_str().unwrap_or("").to_ascii_uppercase(), items)
        })
        .collect();
    key.sort();
    Some(key)
}

pub fn holdout_keys() -> &'static HashSet<BoardKey> {
    static KEYS: OnceLock<HashSet<BoardKey>> = OnceLock::new();
    KEYS.get_or_init(|| {
        HOLDOUTS
            .iter()
            .flat_map(|text| serde_json::from_str::<Vec<Value>>(text).expect("holdout fixture parses"))
            .filter_map(|row| board_key(&row))
            .collect()
    })
}

pub fn is_holdout(row: &Value) -> bool {
    board_key(row).is_some_and(|k| holdout_keys().contains(&k))
}

/// Drops holdout boards from a training or prior source.
pub fn strip_holdout(rows: Vec<Value>) -> Vec<Value> {
    rows.into_iter().filter(|r| !is_holdout(r)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bench(name: &str) -> Vec<Value> {
        let path = format!("{}/../full-match/benchmark/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn every_holdout_board_is_caught() {
        for name in [
            "recorded-ranked-winners-256.json",
            "holdout-public-elite-2026-11-23.json",
            "holdout-leaderboard-2026-11-26.json",
            "holdout-leaderboard-2026-11-26-top4.json",
        ] {
            let rows = bench(name);
            assert!(!rows.is_empty());
            assert!(strip_holdout(rows).is_empty(), "{name} leaked through the guard");
        }
    }

    #[test]
    fn prior_sources_are_deduped() {
        for name in ["public-elite-boards.json", "elite-coach-lineups.json"] {
            let raw = bench(name);
            let kept = strip_holdout(raw.clone());
            assert!(kept.iter().all(|r| !holdout_keys().contains(&board_key(r).unwrap())));
            assert!(!kept.is_empty());
            if name == "public-elite-boards.json" {
                assert_eq!(raw.len() - kept.len(), 56, "holdout duplicates in public-elite-boards changed");
            }
        }
    }

    #[test]
    fn leaderboard_holdout_is_fresh_and_disjoint() {
        let rows = bench("holdout-leaderboard-2026-11-26.json");
        assert_eq!(rows.len(), 1000);
        let older: Vec<Value> = ["recorded-ranked-winners-256.json", "holdout-public-elite-2026-11-23.json", "public-elite-boards.json"]
            .iter()
            .flat_map(|n| bench(n))
            .collect();
        let newest = older.iter().filter_map(|r| r["timeUtc"].as_str()).max().unwrap().to_string();
        let older_keys: HashSet<BoardKey> = older.iter().filter_map(board_key).collect();
        for r in &rows {
            assert!(r["timeUtc"].as_str().unwrap() > newest.as_str(), "holdout board predates an older fixture");
            assert!(!older_keys.contains(&board_key(r).unwrap()), "holdout board duplicates an older fixture");
        }
    }

    #[test]
    fn training_loaders_never_return_holdout_boards() {
        let dir = format!("{}/../full-match/benchmark", env!("CARGO_MANIFEST_DIR"));
        let path = std::path::PathBuf::from(format!("{dir}/recorded-ranked-winners-256.json"));
        assert!(crate::worker::batch_env::load_training_boards(&path, 0).is_err());
        let path = std::path::PathBuf::from(format!("{dir}/public-elite-boards.json"));
        let boards = crate::worker::batch_env::load_training_boards(&path, 0).unwrap();
        let reference = crate::worker::batch_env::load_elite_boards(&path, 0).unwrap();
        // 56 leaked boards under 6.11.2; one of them holds an item v7 removed, so neither loader parses it.
        assert_eq!(reference.len() - boards.len(), 55);
        for name in ["recorded-ranked-winners-256.json", "holdout-public-elite-2026-11-23.json", "holdout-leaderboard-2026-11-26.json"] {
            for row in bench(name) {
                assert!(!crate::worker::human_meta::prior_boards().iter().any(|b| board_key(b) == board_key(&row)));
            }
        }
    }
}
