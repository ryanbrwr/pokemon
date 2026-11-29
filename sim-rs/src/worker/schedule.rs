//! Port of full-match/self-play.ts:shuffle, standings and mirrored validation.
use crate::js::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn shuffle<T>(values: &mut [T], random: &mut Rng) {
    for i in (1..values.len()).rev() {
        let j = (random.next() * (i + 1) as f64).floor() as usize;
        values.swap(i, j);
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchResult {
    pub seed: i64,
    #[serde(
        default,
        rename = "moveVisitAudit",
        skip_serializing_if = "Option::is_none"
    )]
    pub move_visit_audit: Option<Value>,
    #[serde(default, flatten)]
    pub before_order: serde_json::Map<String, Value>,
    pub order: Vec<String>,
    #[serde(default, flatten)]
    pub after_order: serde_json::Map<String, Value>,
    #[serde(default, rename = "nativeRL", skip_serializing_if = "Option::is_none")]
    pub native_rl: Option<Value>,
    #[serde(default, flatten)]
    pub extras: serde_json::Map<String, Value>,
}

pub fn validation_seats(seed: i64, index: usize) -> (i64, [bool; 8]) {
    let match_seed = seed + 1_000_000 + (index / 2) as i64;
    let mut group = [true, true, true, true, false, false, false, false];
    shuffle(&mut group, &mut Rng::new((match_seed as i32) ^ 0x5623));
    if index % 2 != 0 {
        for v in &mut group {
            *v = !*v;
        }
    }
    (match_seed, group)
}
pub fn validation_report(
    contender: &Value,
    rival: &Value,
    results: &[MatchResult],
) -> Result<Value, String> {
    if results.is_empty() {
        return Err("empty validation schedule".into());
    }
    let mut summary = Vec::new();
    for entrant in [contender, rival] {
        let id = entrant["id"].as_str().ok_or("missing entrant ID")?;
        let mut scores = vec![];
        for game in results {
            for (i, seat) in game.order.iter().enumerate() {
                if seat == id {
                    scores.push(i + 1);
                }
            }
        }
        let mean = scores.iter().sum::<usize>() as f64 / scores.len() as f64;
        let mut row = entrant.clone();
        row["matches"] = json!(scores.len());
        row["meanPlace"] = json!(mean);
        row["fitness"] = json!(mean);
        row["wins"] = json!(scores.iter().filter(|&&p| p == 1).count());
        row["topFour"] = json!(scores.iter().filter(|&&p| p <= 4).count());
        summary.push(row);
    }
    summary.sort_by(|a, b| {
        a["fitness"]
            .as_f64()
            .unwrap()
            .total_cmp(&b["fitness"].as_f64().unwrap())
            .then(b["wins"].as_u64().cmp(&a["wins"].as_u64()))
    });
    let candidate = contender["id"].as_str().unwrap();
    let opponent = rival["id"].as_str().unwrap();
    let points: Vec<_> = results
        .iter()
        .map(|game| {
            game.order
                .iter()
                .enumerate()
                .filter(|(_, s)| *s == candidate)
                .map(|(i, _)| {
                    game.order[i + 1..]
                        .iter()
                        .filter(|s| *s == opponent)
                        .count()
                })
                .sum::<usize>()
        })
        .collect();
    let score = points.iter().sum::<usize>() as f64 / (16 * results.len()) as f64;
    let promoted = score >= 0.55;
    Ok(
        json!({"promoted":promoted,"champion":if promoted{contender}else{rival},
        "validation":[{"contender":contender,"summary":summary,"pairScore":score,"pairPoints":points,"results":results}]}),
    )
}

/// Ordered results with a separate simulation process-state equivalent for every worker.
pub fn parallel<T: Send>(
    games: usize,
    workers: usize,
    config: &crate::game::driver::GameConfig,
    job: impl Fn(usize, &mut crate::game::driver::GameConfig) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    let mut states = vec![config.clone(); workers.min(games)];
    retained_parallel(games, &mut states, job)
}
pub(super) fn retained_parallel<T: Send>(
    games: usize,
    states: &mut [crate::game::driver::GameConfig],
    job: impl Fn(usize, &mut crate::game::driver::GameConfig) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let initial = games.min(states.len());
    let next = AtomicUsize::new(initial);
    let mut results = std::thread::scope(|scope| {
        let job = &job;
        let next = &next;
        let threads = states
            .iter_mut()
            .take(initial)
            .enumerate()
            .map(|(first, cfg)| {
                scope.spawn(move || {
                    let mut i = first;
                    let mut rows = vec![];
                    loop {
                        if i >= games {
                            break;
                        }
                        rows.push((i, job(i, cfg)?));
                        i = next.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok::<_, String>(rows)
                })
            })
            .collect::<Vec<_>>();
        let mut rows = vec![];
        for thread in threads {
            rows.extend(thread.join().map_err(|_| "worker thread panicked")??);
        }
        Ok::<_, String>(rows)
    })?;
    results.sort_by_key(|r| r.0);
    Ok(results.into_iter().map(|(_, r)| r).collect())
}
