use crate::{history, tracker::Run};
use pac_fleet::{
    boat::{Config, shard_games},
    bootstrap,
    process::{Result, digest, invoke, write_atomic},
    remote::Cloud,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};
pub fn options<'a>(
    args: &'a [String],
    flags: &[&str],
    names: &[&str],
) -> Result<HashMap<&'a str, Vec<&'a str>>> {
    let mut map = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let (key, inline) = args[i]
            .split_once('=')
            .map_or((args[i].as_str(), None), |(a, b)| (a, Some(b)));
        i += 1;
        let val = if flags.contains(&key) {
            if inline.is_some() {
                return Err(format!("{key} takes no value"));
            }
            "1"
        } else if names.contains(&key) {
            if let Some(v) = inline {
                v
            } else {
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{key} requires a value"))?;
                i += 1;
                v.as_str()
            }
        } else {
            return Err(format!("unknown option {key}"));
        };
        map.entry(key).or_insert_with(Vec::new).push(val);
    }
    Ok(map)
}
pub fn good_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
pub fn worker(cfg: &Config) -> PathBuf {
    std::env::var_os("PAC_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.root.join("sim-rs/target/release/pac-worker"))
}
pub fn home(cfg: &Config) -> PathBuf {
    std::env::var_os("PAC_EXPERIMENT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.root.join(".full-build/experiments"))
}
pub fn local() -> bool {
    std::env::var("PAC_ARENA_LOCAL").as_deref() == Ok("1")
}
pub fn simultaneous_shards(requested: usize) -> usize {
    if !local() {
        return requested;
    }
    let budget = std::env::var("PAC_LOCAL_WORKER_BUDGET")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from));
    requested.min((budget / 16).max(1))
}
pub fn read(p: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)
        .map_err(|e| e.to_string())
}
pub fn put(p: &Path, v: &Value) -> Result<()> {
    write_atomic(p, &serde_json::to_vec(v).map_err(|e| e.to_string())?)
}
pub fn supports(cfg: &Config, args: &[String]) -> Result<()> {
    let (code, _, e) = invoke(
        Command::new(worker(cfg))
            .current_dir(&cfg.root)
            .arg("--supports")
            .args(args),
        Duration::from_secs(20),
    )?;
    if code == 0 { Ok(()) } else { Err(e) }
}
pub fn run_game(
    cfg: &Config,
    cloud: Option<&Cloud>,
    args: &[String],
    target: &Path,
    replays: Option<&Path>,
) -> Result<()> {
    fs::create_dir_all(target.parent().ok_or("invalid output path")?).map_err(|e| e.to_string())?;
    if let Some(cloud) = cloud {
        let mut argv = args.to_vec();
        if let Some(r) = replays {
            argv.push(format!("--fleet-stage-lineups={}", r.display()));
        }
        cloud.run(&argv, target)?;
    } else {
        let mut cmd = Command::new(worker(cfg));
        cmd.current_dir(&cfg.root).args(args);
        if let Some(path) = replays {
            cmd.env("PAC_STAGE_LINEUPS", path);
        }
        let (code, _, e) = invoke(&mut cmd, Duration::from_secs(1200))?;
        if code != 0 {
            return Err(e);
        }
    }
    Ok(())
}
pub fn interval(scores: &[f64], reps: usize, confidence: f64) -> Value {
    if scores.is_empty() {
        return json!({"mean":null,"low":null,"high":null,"n":0});
    }
    if scores.len() == 1 {
        return json!({"mean":scores[0],"low":scores[0],"high":scores[0],"n":1});
    }
    // The original rliable analysis draws unseeded stratified bootstrap samples. Retain the mirrored
    // seed as the resampling unit and use a fixed analysis seed so repeated relogs agree.
    let seed = std::env::var("PAC_ARENA_ANALYSIS_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(88831);
    let boot = bootstrap::means(scores, seed, reps);
    let quantile = |p: f64| {
        let rank = p * (reps - 1) as f64;
        let low = rank.floor() as usize;
        let high = rank.ceil() as usize;
        boot[low] + (boot[high] - boot[low]) * (rank - low as f64)
    };
    json!({"mean":scores.iter().sum::<f64>()/scores.len()as f64,"low":quantile((1.-confidence)*0.5),"high":quantile((1.+confidence)*0.5),"n":scores.len()})
}
pub(crate) fn policy(cfg: &Config, name: &str) -> Result<PathBuf> {
    match name {
        "craft" => Ok(cfg.root.join("full-match/benchmark/practice-policy.json")),
        "baseline" => {
            let d = cfg.root.join("full-match/benchmark");
            let v = read(&d.join("baseline.json"))?;
            let file = d.join(v["baseline"].as_str().ok_or("missing adopted baseline")?);
            if digest(&file)? != v["baselineSha256"] {
                return Err("adopted baseline hash differs".into());
            }
            Ok(file)
        }
        p => Path::new(p).canonicalize().map_err(|e| e.to_string()),
    }
}
struct Arm {
    name: String,
    subject: PathBuf,
    learner: bool,
    flags: Vec<String>,
    policy: Value,
}
fn parse(input: &str, base: &Path, work: &Path, write: bool) -> Result<Arm> {
    let (label, body) = input.split_once('=').unwrap_or((input, ""));
    if !good_name(label) {
        return Err(format!("invalid arm label {label}"));
    }
    let mut arm = Arm {
        name: label.into(),
        subject: base.into(),
        learner: false,
        flags: vec![],
        policy: json!({}),
    };
    for token in body.split(',').filter(|t| !t.is_empty()) {
        if let Some(kv) = token.strip_prefix("policy:") {
            let (k, v) = kv
                .split_once('=')
                .ok_or("policy override needs key=value")?;
            arm.policy[k] = v.parse::<i64>().map_err(|e| e.to_string())?.into();
        } else if let Some(path) = token.strip_prefix("learner:") {
            arm.subject = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
            arm.learner = true;
        } else if let Some(path) = token.strip_prefix("curve:") {
            arm.flags.push(format!(
                "--rl-eval-craft-level-curve={}",
                Path::new(path)
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .display()
            ));
        } else if token.starts_with("--") {
            arm.flags.push(token.into());
        } else {
            return Err(format!("unknown arm token {token}"));
        }
    }
    if !arm.policy.as_object().unwrap().is_empty() {
        let mut v = read(base)?;
        for (k, n) in arm.policy.as_object().unwrap() {
            v[k] = n.clone();
        }
        if write {
            arm.subject = work.join(format!("policy-{label}.json"));
            put(&arm.subject, &v)?;
        }
    }
    Ok(arm)
}
fn argv(arm: &Arm, opponent: &Path, seed: u64, count: u64, dir: &Path) -> Vec<String> {
    let mut args = vec![
        format!(
            "{}={}",
            if arm.learner {
                "--rl-eval"
            } else {
                "--candidate"
            },
            arm.subject.display()
        ),
        format!("--opponent={}", opponent.display()),
        format!("--seed={}", seed as i128 - 1000000),
        format!("--validation-games={count}"),
        "--workers=16".into(),
        format!("--output={}", dir.display()),
        "--capture-opponent-rounds".into(),
        "--capture-both-board-audits".into(),
    ];
    // A Craft-plus-network learner (--rl-foundation) plays through Craft; only direct-action learners get these.
    if arm.learner && !arm.flags.iter().any(|f| f.starts_with("--rl-foundation=")) {
        args.push("--rl-full-actions".into());
        // `--sampled` evaluates the policy as it trains (sampling), not its top choice within each kind.
        if !arm.flags.iter().any(|f| f == "--sampled") {
            args.push("--rl-eval-best-within-kind".into());
        }
    }
    args.extend(arm.flags.iter().filter(|f| *f != "--sampled").cloned());
    args
}
pub fn record(
    root: &Path,
    name: &str,
    label: &str,
    games: &[Value],
    run: &mut Run,
) -> Result<(Value, Value)> {
    let places = history::record_games(root, name, label, games)?;
    let rows = history::stages(name, label, games)?;
    history::write_rows(root, "stages", &format!("{name}--{label}"), &rows)?;
    let score = interval(
        &history::pairs(games)?.values().copied().collect::<Vec<_>>(),
        5000,
        0.95,
    );
    let mut early = (0., 0.);
    let mut late = vec![];
    for row in rows {
        let stage = row["stage"].as_u64().unwrap();
        let mut entry = json!({"stage":stage});
        for (k, v) in row.as_object().unwrap() {
            if !matches!(k.as_str(), "experiment" | "arm" | "stage") && !k.ends_with("seats") {
                entry[format!("by_stage/{k}")] = v.clone();
            }
        }
        run.history(entry)?;
        if (4..=13).contains(&stage)
            && let (Some(rate), Some(n)) = (row["round_win_rate"].as_f64(), row["rounds"].as_f64())
        {
            early.0 += rate * n;
            early.1 += n;
        }
        if (20..=26).contains(&stage)
            && let Some(n) = row["replay_win_rate"].as_f64()
        {
            late.push(n);
        }
    }
    let mut values = json!({"score":score["mean"],"score_low":score["low"],"score_high":score["high"],"first_places":places[0],"mean_place":places.iter().enumerate().map(|(i,n)|(i as u64+1)*n).sum::<u64>()as f64/places.iter().sum::<u64>().max(1)as f64,"games":games.len(),"seed_pairs":score["n"]});
    if early.1 > 0. {
        values["early_round_win_rate"] = (early.0 / early.1).into();
    }
    if !late.is_empty() {
        values["late_replay_win_rate"] = (late.iter().sum::<f64>() / late.len() as f64).into();
    }
    run.bar(
        "placements",
        &format!("{label}: where its seats finished"),
        &["place", "seats"],
        places
            .into_iter()
            .enumerate()
            .map(|(i, n)| json!([i + 1, n]))
            .collect(),
    )?;
    Ok((score, values))
}
fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut p = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .map(|e| e.map(|v| v.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>>>()?;
    p.sort();
    Ok(p)
}
pub fn arena(cfg: &Config, args: &[String], probe: bool) -> Result<()> {
    let opt = options(
        args,
        &["--relog", "--no-early-stop", "--no-cache", "--cold", "--share-boat-pool"],
        &[
            "--name",
            "--arm",
            "--games",
            "--first-seed",
            "--boat",
            "--slots",
            "--base",
            "--opponent",
            "--precision",
            "--reference",
        ],
    )?;
    let get = |k: &str, def: &str| {
        opt.get(k)
            .and_then(|v| v.last())
            .copied()
            .unwrap_or(def)
            .to_owned()
    };
    let n = |k: &str, default: &str| {
        get(k, default)
            .parse::<u64>()
            .map_err(|_| format!("{k} requires an integer"))
    };
    let name = get("--name", "");
    let games = n("--games", "1024")?;
    if !good_name(&name) || games == 0 || games % 16 != 0 {
        return Err("arena requires a lowercase name and a positive multiple of 16 games".into());
    }
    let dir = home(cfg).join("arena").join(&name);
    if opt.contains_key("--relog") {
        if probe {
            return Ok(());
        }
        for arm in files(&dir)?.into_iter().filter(|p| {
            p.is_dir()
                && p.file_name()
                    .is_some_and(|s| good_name(&s.to_string_lossy()))
        }) {
            let label = arm.file_name().unwrap().to_string_lossy().into_owned();
            let mut entries = vec![];
            for f in files(&arm)?
                .into_iter()
                .filter(|f| f.extension().is_some_and(|s| s == "json"))
            {
                entries.extend(history::read_rows(&f)?);
            }
            if entries.is_empty() {
                continue;
            }
            let mut run = Run::start(
                &cfg.root,
                &format!("{name}/{label}"),
                "evaluation",
                &name,
                json!({"experiment":name,"arm":label,"games":entries.len(),"opponent":"Craft","parity":0.5}),
                &["relogged"],
            )?;
            let (_, summary) = record(&cfg.root, &name, &label, &entries, &mut run)?;
            run.finish(summary)?;
        }
        return Ok(());
    }
    let base = policy(cfg, &get("--base", "baseline"))?;
    let opponent = policy(cfg, &get("--opponent", "baseline"))?;
    let work = dir.join(".native");
    let specs = opt.get("--arm").ok_or("at least one --arm is required")?;
    let mut arms = vec![];
    for spec in specs {
        let arm = parse(spec, &base, &work, !probe)?;
        if arms.iter().any(|a: &Arm| a.name == arm.name) {
            return Err(format!("duplicate arm {}", arm.name));
        }
        arms.push(arm);
    }
    let first = n("--first-seed", "1650000001")?;
    let workers = n("--boat", "240")?;
    let slots = if opt.contains_key("--cold") {
        1
    } else {
        n("--slots", "1")?
    };
    let size = shard_games(arms.len() as u64 * games, workers * slots, &[64, 32, 16])?;
    let precision = get("--precision", "0.01")
        .parse::<f64>()
        .map_err(|e| e.to_string())?;
    let reference = opt.get("--reference").map(|v| v[0]);
    if reference.is_some_and(|r| !arms.iter().any(|a| a.name == r)) {
        return Err("unknown reference arm".into());
    }
    for arm in &arms {
        supports(cfg, &argv(arm, &opponent, first, size, &work))?;
    }
    if probe {
        return Ok(());
    }
    let monitor = pac_fleet::live::Monitor::start(
        &cfg.root,
        "Evaluation",
        name.clone(),
        games * arms.len() as u64,
    );
    let mut looks = vec![];
    if !opt.contains_key("--no-early-stop") {
        let mut l = 256;
        while l < games {
            looks.push(l);
            l *= 2;
        }
    }
    let confidence = 1. - 0.05 / (looks.len() + 1) as f64;
    let binary = digest(&worker(cfg))?;
    let base_hash = digest(&base)?;
    let opponent_hash = digest(&opponent)?;
    // PAC_REPLAY_BOARDS swaps in another set of real boards, such as the 1450+ benchmark finals.
    let replay = std::env::var_os("PAC_REPLAY_BOARDS")
        .map(PathBuf::from)
        .unwrap_or_else(|| home(cfg).join("replay-boards.json"));
    let mut runs = vec![];
    for arm in &arms {
        let conf = json!({"experiment":name,"arm":arm.name,"games":games,"firstSeed":first,"opponent":opponent.file_name().unwrap().to_string_lossy(),"base":base.file_name().unwrap().to_string_lossy(),"parity":0.5,"shardGames":size,"workers":workers,"slots":slots,"warmSimulator":!opt.contains_key("--cold"),"bundleSha256":binary,"opponentSha256":opponent_hash,"baseSha256":base_hash,"earlyStopLooks":looks,"earlyStopConfidence":confidence,"earlyStopPrecision":precision,"flags":arm.flags,"policy":arm.policy});
        runs.push(Run::start(
            &cfg.root,
            &format!("{name}/{}", arm.name),
            "evaluation",
            &name,
            conf,
            &[if arm.learner { "learner" } else { "candidate" }],
        )?);
    }
    let largest_wave = looks.iter().copied().chain([games]).scan(0, |previous, end| {
        let length = end - *previous;
        *previous = end;
        Some(length)
    }).max().unwrap();
    let runnable = (largest_wave.div_ceil(size) * arms.len() as u64).div_ceil(slots);
    // Preserve run_timed's four-machine retry path for small evaluations.
    let pool_size = workers.min(runnable.max(4));
    let cloud = std::sync::OnceLock::new();
    let open_cloud = || -> Result<Cloud> {
        let mut c = if opt.contains_key("--share-boat-pool") {
            let mut registered: Vec<_> = cfg.registered()?.into_iter().collect();
            registered.sort();
            let reservation = pac_fleet::boat::WaveStart {
                workers: registered, shared: true, persistent_stream: false, prepaid: 0,
                journal: dir.join("boat-reservations.json"),
            };
            Cloud::open(cfg.clone(), &dir, pool_size as usize, slots as usize, reservation)?
        } else {
            Cloud::arena(cfg.clone(), &dir, pool_size as usize, slots as usize)?
        };
        c.cache = true;
        c.retained = !opt.contains_key("--cold");
        Ok(c)
    };
    let cache = std::env::var_os("PAC_RESULTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.root.join(".full-build/results"))
        .join("shard-cache");
    let started = Instant::now();
    let mut results = vec![vec![]; arms.len()];
    let mut stopped = BTreeMap::new();
    let mut from = 0;
    let mut boundaries = looks.clone();
    boundaries.push(games);
    for until in boundaries {
        let tasks = (from / 2..until / 2)
            .step_by((size / 2) as usize)
            .flat_map(|o| (0..arms.len()).map(move |a| (a, o)))
            .filter(|(a, _)| !stopped.contains_key(a))
            .collect::<Vec<_>>();
        let next = AtomicUsize::new(0);
        let threads = tasks
            .len()
            .min(simultaneous_shards((workers * slots) as usize));
        let rows = thread::scope(|scope| {
            let mut handles = vec![];
            for _ in 0..threads {
                handles.push(scope.spawn(|| {
                    let mut out = vec![];
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= tasks.len() {
                            break;
                        }
                        let (a, offset) = tasks[i];
                        let arm = &arms[a];
                        let seed = first + offset;
                        let count = size.min(until - offset * 2);
                        let mut reused = false;
                        let result = monitor.job.observe(|| {
                            let p = dir.join(&arm.name).join(format!("{seed}-{count}.json"));
                            let mut hashes = vec![];
                            for f in &arm.flags {
                                if let Some((_, path)) = f.split_once('=')
                                    && Path::new(path).is_file()
                                {
                                    hashes.push(digest(Path::new(path))?);
                                }
                            }
                            let replays = (replay.is_file()
                                && arm.flags.iter().any(|f| f.starts_with("--stage-matched")))
                            .then_some(replay.as_path());
                            let key = json!([
                                binary,
                                digest(&arm.subject)?,
                                opponent_hash,
                                arm.flags,
                                hashes,
                                seed,
                                count,
                                replays.map(digest).transpose()?
                            ]);
                            let version = format!("{:x}", Sha256::digest(key.to_string()));
                            let shared = cache.join(format!("{version}.json"));
                            if p.is_file() {
                                reused = true;
                                return history::read_rows(&p);
                            } else if !opt.contains_key("--no-cache") && shared.is_file() {
                                reused = true;
                                let rows = history::read_rows(&shared)?;
                                write_atomic(
                                    &p,
                                    &serde_json::to_vec(&rows).map_err(|e| e.to_string())?,
                                )?;
                                return Ok(rows);
                            }
                            let dest = work.join(format!("{}-{seed}", arm.name));
                            let artifact = dest.join("validation.json");
                            run_game(
                                cfg,
                                if local() { None } else {
                                    Some(cloud.get_or_init(open_cloud).as_ref().map_err(Clone::clone)?)
                                },
                                &argv(arm, &opponent, seed, count, &dest),
                                &artifact,
                                replays,
                            )?;
                            let data = read(&artifact)?;
                            let rows = data["validation"][0]["results"]
                                .as_array()
                                .ok_or("missing arena results")?
                                .iter()
                                .map(history::compact)
                                .collect::<Result<Vec<_>>>()?;
                            if rows.len() != count as usize {
                                return Err(format!("incomplete arena shard {seed}"));
                            }
                            let encoded = serde_json::to_vec(&rows).map_err(|e| e.to_string())?;
                            write_atomic(&p, &encoded)?;
                            if !opt.contains_key("--no-cache") {
                                write_atomic(&shared, &encoded)?;
                            }
                            Ok(rows)
                        });
                        if let Ok(rows) = &result {
                            monitor.job.record(rows.len() as u64, reused);
                        }
                        out.push((i, a, result));
                    }
                    out
                }));
            }
            let mut rows = vec![];
            for h in handles {
                rows.extend(h.join().map_err(|_| "arena shard thread failed")?);
            }
            rows.sort_by_key(|r| r.0);
            Ok::<_, String>(rows)
        })?;
        for (_, a, chunk) in rows {
            results[a].extend(chunk?);
            let vals = history::pairs(&results[a])?
                .values()
                .copied()
                .collect::<Vec<_>>();
            let live = interval(&vals, 1000, 0.95);
            runs[a].history(json!({"games":results[a].len(),"running/score":live["mean"],"running/low":live["low"],"running/high":live["high"],"running/seconds":started.elapsed().as_secs_f64()}))?;
        }
        if until < games {
            let base = reference
                .and_then(|r| arms.iter().position(|a| a.name == r))
                .map(|i| history::pairs(&results[i]))
                .transpose()?;
            for (a, arm) in arms.iter().enumerate() {
                if stopped.contains_key(&a) || reference == Some(&arm.name) {
                    continue;
                }
                let p = history::pairs(&results[a])?;
                let vals = p
                    .iter()
                    .filter_map(|(seed, val)| {
                        if let Some(b) = &base {
                            b.get(seed).map(|x| val - x)
                        } else {
                            Some(*val)
                        }
                    })
                    .collect::<Vec<_>>();
                let ci = interval(&vals, 2000, confidence);
                let low = ci["low"].as_f64().unwrap();
                let high = ci["high"].as_f64().unwrap();
                let null = if base.is_some() { 0. } else { 0.5 };
                if low > null || high < null || high - low <= 2. * precision {
                    stopped.insert(a, until);
                }
            }
            if let Some(i) = reference.and_then(|r| arms.iter().position(|a| a.name == r))
                && stopped.len() + 1 == arms.len()
            {
                stopped.insert(i, until);
            }
        }
        monitor.job.set_target(
            (arms.len() - stopped.len()) as u64 * games + stopped.values().sum::<u64>(),
        );
        from = until;
    }
    let elapsed = started.elapsed().as_secs_f64();
    let reference_scores = reference
        .and_then(|r| arms.iter().position(|a| a.name == r))
        .map(|i| history::pairs(&results[i]))
        .transpose()?;
    let mut report = json!({});
    for (i, mut run) in runs.into_iter().enumerate() {
        let label = &arms[i].name;
        let (score, mut summary) = record(&cfg.root, &name, label, &results[i], &mut run)?;
        summary["stopped_early"] = stopped.contains_key(&i).into();
        summary["stopped_at_games"] = json!(stopped.get(&i));
        summary["games_per_second"] = (results[i].len() as f64 / elapsed.max(1.)).into();
        report[label] = score;
        if let Some(base) = &reference_scores
            && reference != Some(label)
        {
            let values = history::pairs(&results[i])?
                .iter()
                .filter_map(|(k, v)| base.get(k).map(|b| v - b))
                .collect::<Vec<_>>();
            let ci = interval(&values, 5000, 0.95);
            summary["reference"] = json!(reference);
            summary["paired_seeds"] = ci["n"].clone();
            for (k, key) in [
                ("mean", "difference"),
                ("low", "difference_low"),
                ("high", "difference_high"),
            ] {
                summary[key] = ci[k].clone();
            }
            report[label]["difference"] = ci;
        }
        run.finish(summary)?;
    }
    println!(
        "{}",
        json!({"experiment":name,"seconds":elapsed.round(),"arms":report})
    );
    monitor.finish();
    Ok(())
}
