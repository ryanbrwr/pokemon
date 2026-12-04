//! Rollout search over the hero's early and mid-game decisions in the holdout eval (`PAC_DSEARCH`).
//!
//! At a searched decision the process forks once per (candidate, rollout). Each child plays the candidate, then
//! continues the game with the same policy and reports `score place board_wr` through a pipe; the parent plays
//! the candidate with the best mean score. `PAC_DSEARCH=expert` reseeds the world and sampler RNG in every child
//! (fresh futures, common across candidates), so the search never sees the real seed's future.
//! `PAC_DSEARCH_AGG=vote` (with `expert`) aggregates by PIMC vote: each fresh future is a hindsight oracle over the
//! candidates and the most-picked candidate wins, instead of the paired z-test on mean scores. `PAC_DSEARCH=oracle`
//! keeps the real RNG, so each child sees exactly the future the real game will have (hindsight, one rollout).
//! Rollouts are scored against non-holdout elite boards only (`load_training_boards`). Forking needs a
//! single-threaded process, so run with `--threads 1` and shard games with `PAC_HOLDOUT_OFFSET`.
use crate::models::player::Side;
use crate::trace::{FightCase, value_fight};
use serde_json::json;
use std::sync::Arc;

pub struct SearchCfg {
    pub oracle: bool,
    pub lo: i32,
    pub hi: i32,
    pub k: usize,
    pub n: usize,
    pub pmax: f32,
    pub pmin: f32,
    pub kinds: Vec<i32>,
    pub bouts: usize,
    pub board_weight: f64,
    pub margin: f64,
    pub z: f64,
    pub vote: bool,
    pub timeout: u32,
    pub per_stage: usize,
    pub max_decisions: usize,
    pub log: Option<String>,
    pub elite: Arc<Vec<Side>>,
}

fn env<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

pub fn mix(a: u64, b: u64, c: u64) -> u64 {
    let mut x = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ c.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl SearchCfg {
    pub fn from_env() -> Result<Option<SearchCfg>, String> {
        let oracle = match std::env::var("PAC_DSEARCH").as_deref() {
            Ok("oracle") => true,
            Ok("expert") => false,
            _ => return Ok(None),
        };
        let kinds = std::env::var("PAC_DSEARCH_KINDS")
            .unwrap_or_else(|_| "advance,reroll,xp,buy,sell,choice,equip,combine".into())
            .split(',')
            .map(|k| {
                crate::training::KINDS
                    .iter()
                    .position(|x| *x == k)
                    .map(|i| i as i32)
                    .ok_or_else(|| format!("unknown PAC_DSEARCH_KINDS kind {k}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let elite_path =
            std::env::var("PAC_DSEARCH_ELITE").unwrap_or_else(|_| "full-match/benchmark/public-elite-boards.json".into());
        let elite = super::batch_env::load_training_boards(std::path::Path::new(&elite_path), 4)?;
        Ok(Some(SearchCfg {
            oracle,
            lo: env("PAC_DSEARCH_LO", 5),
            hi: env("PAC_DSEARCH_HI", 20),
            k: env("PAC_DSEARCH_K", 3),
            n: if oracle { 1 } else { env("PAC_DSEARCH_N", 8) },
            pmax: env("PAC_DSEARCH_PMAX", 0.9),
            pmin: env("PAC_DSEARCH_PMIN", 0.03),
            kinds,
            bouts: env("PAC_DSEARCH_BOUTS", 4),
            board_weight: env("PAC_DSEARCH_W", 1.0),
            margin: env("PAC_DSEARCH_MARGIN", 0.0),
            vote: std::env::var("PAC_DSEARCH_AGG").as_deref() == Ok("vote"),
            z: env("PAC_DSEARCH_Z", if oracle { 0.0 } else { 1.0 }),
            timeout: env("PAC_DSEARCH_TIMEOUT", 300),
            per_stage: env("PAC_DSEARCH_PER_STAGE", usize::MAX),
            max_decisions: env("PAC_DSEARCH_MAX", usize::MAX),
            log: std::env::var("PAC_DSEARCH_LOG").ok(),
            elite: Arc::new(elite),
        }))
    }

    /// Rollout scoring for macro-plan search (`PAC_MPLAN=search`): fresh futures, the same score and paired test.
    pub fn for_macro() -> Result<SearchCfg, String> {
        let elite_path =
            std::env::var("PAC_DSEARCH_ELITE").unwrap_or_else(|_| "full-match/benchmark/public-elite-boards.json".into());
        let elite = super::batch_env::load_training_boards(std::path::Path::new(&elite_path), 4)?;
        Ok(SearchCfg {
            oracle: false,
            lo: 0,
            hi: 0,
            k: 0,
            n: env("PAC_MPLAN_N", 8),
            pmax: 0.0,
            pmin: 0.0,
            kinds: vec![],
            bouts: env("PAC_DSEARCH_BOUTS", 4),
            board_weight: env("PAC_DSEARCH_W", 1.0),
            margin: env("PAC_DSEARCH_MARGIN", 0.0),
            vote: false,
            z: env("PAC_MPLAN_Z", 1.0),
            timeout: env("PAC_DSEARCH_TIMEOUT", 300),
            per_stage: 0,
            max_decisions: 0,
            log: std::env::var("PAC_DSEARCH_LOG").ok(),
            elite: Arc::new(elite),
        })
    }

    /// Top-K actions by policy probability (always including the sampled one) when the decision is worth searching.
    pub fn candidates(&self, stage: i32, logp: &[f32], kinds: &[i32], sampled: usize) -> Option<Vec<(usize, f32)>> {
        if stage < self.lo || stage > self.hi || logp.len() < 2 {
            return None;
        }
        let max = logp.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let z: f32 = logp.iter().map(|v| (v - max).exp()).sum();
        let p: Vec<f32> = logp.iter().map(|v| (v - max).exp() / z).collect();
        let mut order: Vec<usize> = (0..p.len()).collect();
        order.sort_by(|&a, &b| p[b].total_cmp(&p[a]));
        if p[order[0]] >= self.pmax {
            return None;
        }
        let mut c: Vec<usize> =
            order.into_iter().take(self.k).filter(|&i| i == sampled || p[i] >= self.pmin).collect();
        if !c.contains(&sampled) {
            c.pop();
            c.push(sampled);
        }
        (c.len() >= 2 && c.iter().any(|&i| self.kinds.contains(&kinds[i])))
            .then(|| c.into_iter().map(|i| (i, p[i])).collect())
    }

    /// Rollout score of a finished hero game: placement reward plus the final board's win rate against elite boards.
    pub fn score(&self, hero: &Side, place: i32, stage: i32, seed: i64, rollout: usize) -> (f64, f64) {
        let n = self.elite.len();
        let fight_stage = (stage.max(20) as f64).min(36.0);
        let mut wins = 0.0;
        let mut bouts = 0.0;
        for k in 0..self.bouts {
            let r = mix(seed as u64, rollout as u64, k as u64) as usize % n;
            for &red in &[false, true] {
                let (blue, right) = if red { (&self.elite[r], hero) } else { (hero, &self.elite[r]) };
                let case = FightCase {
                    id: "dsearch".into(),
                    seed: (mix(seed as u64, rollout as u64 + 7, k as u64 * 2 + red as u64) % 1_000_000_007) as f64,
                    stage: fight_stage,
                    blue: blue.clone(),
                    red: right.clone(),
                    ghost: None,
                    pve: None,
                    rule: None,
                    tick_ms: Some(25.0),
                };
                let res = value_fight(&case, red);
                wins += match (res.winner, red) {
                    ("blue", false) | ("red", true) => 1.0,
                    ("red", false) | ("blue", true) => 0.0,
                    _ => 0.5,
                };
                bouts += 1.0;
            }
        }
        let wr = if bouts > 0.0 { wins / bouts } else { 0.0 };
        ((4.5 - place as f64) / 3.5 + self.board_weight * wr, wr)
    }

    /// Switch away from the sampled action only when the best candidate's rollouts beat it, paired by rollout
    /// (candidates share each rollout's future RNG), by more than `margin` and `z` standard errors.
    pub fn accepts(&self, sampled: &[Option<f64>], best: &[Option<f64>]) -> bool {
        let d: Vec<f64> = sampled.iter().zip(best).filter_map(|(a, b)| Some((*b)? - (*a)?)).collect();
        if d.is_empty() {
            return false;
        }
        let n = d.len() as f64;
        let mean = d.iter().sum::<f64>() / n;
        let se = if d.len() > 1 { (d.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0) / n).sqrt() } else { 0.0 };
        mean > self.margin && mean > self.z * se
    }

    /// PIMC vote: each sampled future is a hindsight oracle that picks its best candidate (the sampled action on a
    /// tie); the candidate picked by the most futures wins, and the sampled action keeps any tied plurality.
    pub fn vote_winner(&self, per_rollout: &[Vec<Option<f64>>], sampled: usize) -> usize {
        let mut votes = vec![0usize; per_rollout.len()];
        for j in 0..self.n {
            let vals: Vec<Option<f64>> = per_rollout.iter().map(|r| r.get(j).copied().flatten()).collect();
            if vals.iter().any(Option::is_none) {
                continue;
            }
            let best = vals.iter().flatten().cloned().fold(f64::NEG_INFINITY, f64::max);
            let pick = if vals[sampled] == Some(best) { sampled } else { vals.iter().position(|v| *v == Some(best)).unwrap() };
            votes[pick] += 1;
        }
        let top = votes.iter().copied().max().unwrap_or(0);
        if votes[sampled] == top { sampled } else { votes.iter().position(|&v| v == top).unwrap() }
    }

    pub fn log_decision(&self, row: serde_json::Value) {
        use std::io::Write;
        if let Some(path) = &self.log {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = f.write_all(format!("{row}\n").as_bytes());
            }
        }
    }
}

pub enum Fork {
    Child(i32),
    Parent(Option<(f64, f64, f64)>),
}

/// Forks one rollout. The child gets the pipe's write end; the parent blocks until the child reports or dies.
pub fn fork(timeout: u32) -> Result<Fork, String> {
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(format!("dsearch pipe: {}", std::io::Error::last_os_error()));
    }
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
        return Err(format!("dsearch fork: {}", std::io::Error::last_os_error()));
    }
    if pid == 0 {
        unsafe {
            libc::close(fds[0]);
            libc::alarm(timeout);
        }
        return Ok(Fork::Child(fds[1]));
    }
    unsafe { libc::close(fds[1]) };
    let mut out = vec![];
    let mut buf = [0u8; 256];
    loop {
        let n = unsafe { libc::read(fds[0], buf.as_mut_ptr().cast(), buf.len()) };
        if n > 0 {
            out.extend_from_slice(&buf[..n as usize]);
        } else if n == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }
    unsafe { libc::close(fds[0]) };
    let mut status = 0;
    while unsafe { libc::waitpid(pid, &mut status, 0) } < 0
        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
    {}
    let text = String::from_utf8_lossy(&out);
    let f: Vec<f64> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let ok = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 && f.len() == 3;
    Ok(Fork::Parent(ok.then(|| (f[0], f[1], f[2]))))
}

/// Child side: report the rollout and exit without running destructors or the holdout bouts.
pub fn report(fd: i32, score: f64, place: i32, wr: f64) -> ! {
    let line = format!("{score} {place} {wr}\n");
    unsafe {
        libc::write(fd, line.as_ptr().cast(), line.len());
        libc::close(fd);
        libc::_exit(0)
    }
}

pub fn decision_row(
    seed: i64,
    stage: i32,
    decision: usize,
    kinds: &[i32],
    cands: &[(usize, f32)],
    stats: &[(f64, f64, f64, usize)],
    sampled: usize,
    chosen: usize,
) -> serde_json::Value {
    let kind = |i: usize| crate::training::KINDS.get(kinds[i] as usize).copied().unwrap_or("?");
    json!({
        "seed": seed, "stage": stage, "decision": decision,
        "sampled": sampled, "sampledKind": kind(sampled), "chosen": chosen, "chosenKind": kind(chosen),
        "candidates": cands.iter().zip(stats).map(|(&(i, p), &(m, place, wr, n))| json!({
            "index": i, "kind": kind(i), "prior": p, "mean": m, "place": place, "wr": wr, "n": n,
        })).collect::<Vec<_>>(),
    })
}
