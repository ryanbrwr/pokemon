//! Goal-conditioned trajectory synthesis toward scraped human final boards (`rollout_net --mode synth`).
//!
//! For each target board the hero (a `.pacnet`, normally s2_v2 with `PAC_MACRO_ONLY=2 PAC_META_DEPLOY=1`) plays
//! `seeds` fresh games against the opponent lobby. Its logits get a target bonus that depends only on the target
//! and the current state: buying a shop unit of a target family (+`buy`), selling one (−`buy`), equipping an item
//! the target carries on that family (+`item`), moving a target unit onto the field or a non-target unit off it
//! (+`field`, and the reverse −`field`). Nothing reads the future: every decision is one a player who
//! committed to the target at the start could make from what it sees. The search is over seeds, so the shops
//! that support the target arrive naturally; the best-matching seed is kept.
//!
//! Output (per process): `trajectories.jsonl` with every tried seed's match metrics, the kept seed's action and
//! steer sequence (a deterministic replay), and a collect_bc-format CSR dataset (`teacher_action` = the action
//! played) for the kept trajectories that pass `PAC_SYNTH_MIN_COV` and `PAC_SYNTH_MAX_PLACE` (default 4). Knobs: `PAC_SYNTH_SEEDS`
//! (8), `PAC_SYNTH_BUY` (6), `PAC_SYNTH_ITEM` (3), `PAC_SYNTH_FIELD` (3), `PAC_SYNTH_FROM` (stage 1), `PAC_SYNTH_CSR` (1).
use super::*;
use crate::enums::{Item, Pkm};
use crate::policy::tactics::capture_side;
use crate::worker::entity_net::{EntityNet, NetScratch};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct SynthCfg {
    pub seeds: usize,
    pub buy_bonus: f32,
    pub item_bonus: f32,
    pub field_bonus: f32,
    pub from_stage: i32,
    pub min_cov: f64,
    pub max_place: i32,
    pub csr: bool,
    pub temperature: f32,
    pub max_moves: i32,
    pub seed_base: i64,
    pub threads: usize,
}

impl SynthCfg {
    pub fn from_env(seed_base: i64, threads: usize, temperature: f32, max_moves: i32) -> Self {
        let env = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        Self {
            seeds: env("PAC_SYNTH_SEEDS", 8.0) as usize,
            buy_bonus: env("PAC_SYNTH_BUY", 6.0) as f32,
            item_bonus: env("PAC_SYNTH_ITEM", 3.0) as f32,
            field_bonus: env("PAC_SYNTH_FIELD", 3.0) as f32,
            from_stage: env("PAC_SYNTH_FROM", 1.0) as i32,
            min_cov: env("PAC_SYNTH_MIN_COV", 0.0),
            max_place: env("PAC_SYNTH_MAX_PLACE", 4.0) as i32,
            csr: env("PAC_SYNTH_CSR", 1.0) != 0.0,
            temperature,
            max_moves,
            seed_base,
            threads,
        }
    }
}

pub fn family(name: Pkm) -> Pkm {
    crate::game::data::game_data()
        .pokemons
        .get(name.as_str())
        .and_then(|d| d.family.as_deref())
        .and_then(Pkm::parse)
        .unwrap_or(name)
}

pub struct Target {
    pub record_id: String,
    pub place: i64,
    pub elo: i64,
    /// (family, exact unit, items)
    pub units: Vec<(Pkm, Pkm, Vec<Item>)>,
}

impl Target {
    pub fn from_row(row: &serde_json::Value) -> Option<Target> {
        let mut units = Vec::new();
        for u in row["units"].as_array()? {
            let p = Pkm::parse(u["name"].as_str()?)?;
            let mut items = Vec::new();
            for it in u["items"].as_array()? {
                items.push(Item::parse(it.as_str()?)?);
            }
            units.push((family(p), p, items));
        }
        if units.is_empty() {
            return None;
        }
        Some(Target {
            record_id: row["recordId"].as_str().unwrap_or("").to_string(),
            place: row["place"].as_i64().unwrap_or(0),
            elo: row["elo"].as_i64().unwrap_or(0),
            units,
        })
    }

    fn has_family(&self, f: Pkm) -> bool {
        self.units.iter().any(|u| u.0 == f)
    }

    fn wants_item(&self, f: Pkm, item: Item) -> bool {
        self.units.iter().any(|u| u.0 == f && u.2.contains(&item))
    }
}

/// How close a final board is to the target: share of target families fielded, share of target units fielded at
/// the exact evolution (star) form, and share of the target's (family, item) pairs present on the field.
#[derive(Clone, Copy, Default, serde::Serialize)]
pub struct Match {
    pub owned: f64,
    pub cov: f64,
    pub exact: f64,
    pub items: f64,
}

impl Match {
    pub fn score(&self) -> f64 {
        self.cov + 0.5 * self.exact + 0.5 * self.items
    }
}

pub fn match_board(t: &Target, side: &crate::models::player::Side) -> Match {
    let field: Vec<(Pkm, Pkm, Vec<Item>)> = side
        .units
        .iter()
        .filter(|u| u.y > 0.0)
        .filter_map(|u| {
            let p = Pkm::parse(&u.name)?;
            Some((family(p), p, u.items.iter().filter_map(|i| Item::parse(i)).collect()))
        })
        .collect();
    let mut used = vec![false; field.len()];
    let (mut fam_hit, mut exact_hit, mut item_hit, mut item_total) = (0usize, 0usize, 0usize, 0usize);
    for (f, p, items) in &t.units {
        item_total += items.len();
        let pick = (0..field.len())
            .filter(|&i| !used[i] && field[i].0 == *f)
            .max_by_key(|&i| (field[i].1 == *p) as usize * 10 + field[i].2.iter().filter(|x| items.contains(x)).count());
        if let Some(i) = pick {
            used[i] = true;
            fam_hit += 1;
            exact_hit += (field[i].1 == *p) as usize;
            item_hit += items.iter().filter(|x| field[i].2.contains(x)).count();
        }
    }
    let n = t.units.len().max(1) as f64;
    let all: Vec<Pkm> = side.units.iter().filter_map(|u| Pkm::parse(&u.name)).map(family).collect();
    let mut taken = vec![false; all.len()];
    let mut owned = 0usize;
    for (f, _, _) in &t.units {
        if let Some(i) = (0..all.len()).find(|&i| !taken[i] && all[i] == *f) {
            taken[i] = true;
            owned += 1;
        }
    }
    Match {
        owned: owned as f64 / n,
        cov: fam_hit as f64 / n,
        exact: exact_hit as f64 / n,
        items: if item_total == 0 { 1.0 } else { item_hit as f64 / item_total as f64 },
    }
}

fn unit_at(g: &Game, seat: usize, x: i32, y: i32) -> Option<Pkm> {
    g.world.players[seat]
        .board
        .keys()
        .into_iter()
        .find(|id| g.world[*id].position_x == x && g.world[*id].position_y == y)
        .map(|id| g.world[id].name)
}

fn unit_by_id(g: &Game, seat: usize, id: &str) -> Option<Pkm> {
    g.world.players[seat].board.keys().into_iter().find(|p| &*g.world[*p].id == id).map(|p| g.world[p].name)
}

/// Target bonus per legal action; zero for every action the target says nothing about.
fn bias(slot: &EnvSlot, seat: usize, t: &Target, cfg: &SynthCfg, n_act: usize, out: &mut [f32]) {
    let g = &slot.g;
    for i in 0..n_act {
        let b = match slot.pending_actions.get(i) {
            Some(Action::Buy(k)) => g.state.players[seat]
                .shop
                .get(*k)
                .filter(|&&n| n != Pkm::DEFAULT && t.has_family(family(n)))
                .map_or(0.0, |_| cfg.buy_bonus),
            Some(Action::Sell(id)) => unit_by_id(g, seat, id).filter(|&n| t.has_family(family(n))).map_or(0.0, |_| -cfg.buy_bonus),
            Some(Action::Equip { item, x, y }) => {
                unit_at(g, seat, *x, *y).filter(|&n| t.wants_item(family(n), *item)).map_or(0.0, |_| cfg.item_bonus)
            }
            Some(Action::Move { id, y, .. }) if *y > 0 => {
                unit_by_id(g, seat, id).filter(|&n| t.has_family(family(n))).map_or(0.0, |_| cfg.field_bonus)
            }
            Some(Action::Switch { id, x, y }) => {
                let mover = unit_by_id(g, seat, id).map(|n| t.has_family(family(n)));
                let other = unit_at(g, seat, *x, *y).map(|n| t.has_family(family(n)));
                match (mover, *y > 0, other) {
                    (Some(true), true, Some(false) | None) => cfg.field_bonus,
                    (Some(true), false, Some(false) | None) => -cfg.field_bonus,
                    (Some(false), false, Some(true)) => cfg.field_bonus,
                    (Some(false), true, Some(true)) => -cfg.field_bonus,
                    _ => 0.0,
                }
            }
            _ => 0.0,
        };
        out[i] += b;
    }
}

struct Run {
    seed: i64,
    seat: usize,
    place: i32,
    stage: i32,
    m: Match,
    actions: Vec<i32>,
    steers: Vec<[f32; 2]>,
    shard: CsrShard,
    biased: usize,
    tbuys: usize,
}

#[allow(clippy::too_many_arguments)]
fn play(
    slot: &mut EnvSlot,
    net: &EntityNet,
    scratch: &mut NetScratch,
    hidden: &mut [f32],
    t: Option<&Target>,
    cfg: &SynthCfg,
    seed: i64,
    seat: usize,
    record: bool,
) -> Result<Run, String> {
    hidden.fill(0.0);
    let mut rng = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = slot.reset(seed, seat)?;
    let mut shard = CsrShard::default();
    let (mut actions, mut steers) = (Vec::new(), Vec::new());
    let mut last_stage = out.stage;
    let mut moves = 0i32;
    let mut biased = 0usize;
    let mut tbuys = 0usize;
    while out.done == 0 {
        if out.stage != last_stage {
            moves = 0;
            last_stage = out.stage;
        }
        let n_act = (out.action_count.max(0) as usize).min(MAX_ACTIONS);
        let mask_move = cfg.max_moves > 0 && moves >= cfg.max_moves;
        let net_out = net.forward(&out, hidden, false, mask_move, scratch);
        if let (Some(t), true) = (t, out.stage >= cfg.from_stage) {
            let before = sample_action(&scratch.joint_log_probs, n_act, true, 1.0, &mut 1u64).0;
            bias(slot, seat, t, cfg, n_act, &mut scratch.joint_log_probs);
            biased += (sample_action(&scratch.joint_log_probs, n_act, true, 1.0, &mut 1u64).0 != before) as usize;
        }
        let (a, _) = sample_action(&scratch.joint_log_probs, n_act, false, cfg.temperature, &mut rng);
        if let (Some(t), Some(Action::Buy(k))) = (t, slot.pending_actions.get(a)) {
            tbuys += slot.g.state.players[seat].shop.get(*k).is_some_and(|&n| t.has_family(family(n))) as usize;
        }
        if record && n_act > 0 {
            out.teacher_action = a as i32;
            out.teacher_steer = net_out.steer;
            shard.append_step(&out);
        }
        if cfg.max_moves > 0 && out.action_kind[a] == 5 {
            moves += 1;
        }
        actions.push(a as i32);
        steers.push(net_out.steer);
        out = slot.step(a as i32, net_out.steer[0], net_out.steer[1])?;
    }
    let place = out.placement.clamp(1, 8);
    let m = t.map(|t| match_board(t, &capture_side(&slot.g, seat))).unwrap_or_default();
    Ok(Run { seed, seat, place, stage: out.stage, m, actions, steers, shard, biased, tbuys })
}

pub struct SynthSummary {
    pub targets: usize,
    /// Targets whose best seed passed the keep filters.
    pub kept: usize,
    /// CSR decisions written (0 with `PAC_SYNTH_CSR=0`; rebuild them with `--mode synth-replay`).
    pub decisions: usize,
    pub elapsed_secs: f64,
}

/// Runs synthesis for `targets`, writing `trajectories.jsonl` and the CSR dataset into `out_dir`.
pub fn synth_targets(
    net: Arc<EntityNet>,
    opponent: &Policy,
    targets: Vec<Target>,
    cfg: SynthCfg,
    out_dir: &std::path::Path,
) -> Result<SynthSummary, String> {
    use std::io::Write;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let t0 = std::time::Instant::now();
    let targets = Arc::new(targets);
    let cfg = Arc::new(cfg);
    let next = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicUsize::new(0));
    let kept_rows = Arc::new(AtomicUsize::new(0));
    let log = Arc::new(std::sync::Mutex::new(
        std::fs::File::create(out_dir.join("trajectories.jsonl")).map_err(|e| e.to_string())?,
    ));
    let n_threads = cfg.threads.max(1).min(targets.len().max(1));
    let mut handles = Vec::new();
    for tid in 0..n_threads {
        let (net, opp, targets, cfg, next, done, log, kept_rows) = (
            net.clone(),
            opponent.clone(),
            targets.clone(),
            cfg.clone(),
            next.clone(),
            done.clone(),
            log.clone(),
            kept_rows.clone(),
        );
        handles.push(
            std::thread::Builder::new()
                .name(format!("pac-synth-{tid}"))
                .spawn(move || -> Result<CsrShard, String> {
                    let mut slot = EnvSlot::new(opp, false, false, false);
                    let mut scratch = NetScratch::new(net.d_model);
                    let mut hidden = vec![0.0f32; net.d_model];
                    let mut merged = CsrShard::default();
                    loop {
                        let ti = next.fetch_add(1, Ordering::Relaxed);
                        if ti >= targets.len() {
                            break;
                        }
                        let t = &targets[ti];
                        let tkey = crate::worker::decision_search::mix(cfg.seed_base as u64, ti as u64, 0x5e7d);
                        let mut best: Option<Run> = None;
                        let mut tried = Vec::with_capacity(cfg.seeds);
                        for j in 0..cfg.seeds {
                            let seed = (crate::worker::decision_search::mix(tkey, j as u64, 1) & 0x3fff_ffff) as i64;
                            let seat = (ti + j) % 8;
                            let run = play(&mut slot, &net, &mut scratch, &mut hidden, Some(t), &cfg, seed, seat, cfg.csr)?;
                            tried.push(serde_json::json!({
                                "seed": run.seed, "seat": run.seat, "place": run.place, "stage": run.stage,
                                "owned": run.m.owned, "cov": run.m.cov, "exact": run.m.exact, "items": run.m.items, "biased": run.biased, "tbuys": run.tbuys,
                            }));
                            let better = best.as_ref().is_none_or(|b| {
                                (run.m.score(), -run.place) > (b.m.score(), -b.place)
                            });
                            if better {
                                best = Some(run);
                            }
                        }
                        let b = best.unwrap();
                        let keep = b.m.cov >= cfg.min_cov && b.place <= cfg.max_place;
                        let row = serde_json::json!({
                            "target": t.record_id, "targetPlace": t.place, "targetElo": t.elo,
                            "targetUnits": t.units.len(), "seed": b.seed, "seat": b.seat, "place": b.place,
                            "stage": b.stage, "owned": b.m.owned, "cov": b.m.cov, "exact": b.m.exact, "items": b.m.items, "kept": keep,
                            "decisions": b.actions.len(), "actions": b.actions, "steers": b.steers, "tried": tried,
                        });
                        kept_rows.fetch_add(keep as usize, Ordering::Relaxed);
                        if keep && cfg.csr {
                            let mut sb = b.shard;
                            let n = sb.entity_count.len();
                            sb.placement.resize(n, b.place as i8);
                            sb.episode_id.resize(n, 0);
                            sb.episodes = 1;
                            sb.lobbies = 1;
                            sb.placement_sum = b.place as u64;
                            let off = merged.episodes as i32;
                            merged.merge_from(&sb, off);
                        }
                        writeln!(log.lock().unwrap(), "{row}").map_err(|e| e.to_string())?;
                        let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if d % 10 == 0 || d == targets.len() {
                            eprintln!("[synth] targets {d}/{} | {:.1}s", targets.len(), t0.elapsed().as_secs_f64());
                        }
                    }
                    Ok(merged)
                })
                .map_err(|e| format!("spawn synth worker {tid}: {e}"))?,
        );
    }
    let mut merged = CsrShard::default();
    for h in handles {
        let s = h.join().map_err(|_| "synth worker panicked".to_string())??;
        let off = merged.episodes as i32;
        merged.merge_from(&s, off);
    }
    let decisions = merged.entity_count.len();
    let kept = kept_rows.load(Ordering::Relaxed);
    if decisions > 0 {
        write_csr(&merged, out_dir)?;
    }
    Ok(SynthSummary { targets: targets.len(), kept, decisions, elapsed_secs: t0.elapsed().as_secs_f64() })
}

/// Replays kept trajectories from `trajectories.jsonl` (seed, seat, actions, steers) and rebuilds their CSR
/// dataset, checking the replay ends at the logged placement. Lets the compact JSONL stand in for the npy files.
pub fn replay_trajectories(opponent: &Policy, rows: &[serde_json::Value], out_dir: &std::path::Path) -> Result<(usize, usize), String> {
    let mut slot = EnvSlot::new(opponent.clone(), false, false, false);
    let mut merged = CsrShard::default();
    let mut mismatched = 0usize;
    for row in rows.iter().filter(|r| r["kept"].as_bool() == Some(true)) {
        let seed = row["seed"].as_i64().ok_or("row without seed")?;
        let seat = row["seat"].as_u64().ok_or("row without seat")? as usize;
        let actions: Vec<i32> = row["actions"].as_array().ok_or("row without actions")?.iter().map(|a| a.as_i64().unwrap_or(0) as i32).collect();
        let steers: Vec<[f32; 2]> = row["steers"]
            .as_array()
            .ok_or("row without steers")?
            .iter()
            .map(|s| [s[0].as_f64().unwrap_or(0.0) as f32, s[1].as_f64().unwrap_or(0.0) as f32])
            .collect();
        let mut out = slot.reset(seed, seat)?;
        let mut sb = CsrShard::default();
        let mut k = 0usize;
        while out.done == 0 && k < actions.len() {
            out.teacher_action = actions[k];
            out.teacher_steer = steers[k];
            if out.action_count > 0 {
                sb.append_step(&out);
            }
            out = slot.step(actions[k], steers[k][0], steers[k][1])?;
            k += 1;
        }
        let place = out.placement.clamp(1, 8);
        if out.done == 0 || k != actions.len() || Some(place as i64) != row["place"].as_i64() {
            mismatched += 1;
            continue;
        }
        let n = sb.entity_count.len();
        sb.placement.resize(n, place as i8);
        sb.episode_id.resize(n, 0);
        sb.episodes = 1;
        sb.lobbies = 1;
        sb.placement_sum = place as u64;
        let off = merged.episodes as i32;
        merged.merge_from(&sb, off);
    }
    if merged.entity_count.is_empty() {
        return Err("no kept trajectories replayed".into());
    }
    write_csr(&merged, out_dir)?;
    Ok((merged.episodes, mismatched))
}

