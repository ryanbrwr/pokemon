use super::{
    boat::Config,
    bootstrap,
    process::{Result, write_atomic},
    remote::Cloud,
    wave::{digest, run_worker},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

fn read(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| e.to_string())
}
fn put(path: &Path, row: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(row).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}
fn increment(bucket: &mut Value, key: String) {
    let n = bucket.get(&key).and_then(Value::as_u64).unwrap_or(0);
    bucket[key] = (n + 1).into();
}
pub struct Evaluation<'a> {
    pub candidate: &'a Path,
    pub opponent: &'a Path,
    pub label: String,
    pub scripted: bool,
    pub best: bool,
    pub control_best: bool,
    pub games: u64,
    pub games_per_shard: u64,
    pub first: u64,
    pub workers: u64,
    pub budget: u64,
    pub output: PathBuf,
    pub detail: bool,
    pub worker: &'a Path,
    pub cloud: Option<&'a Cloud>,
    pub boat_only: bool,
    pub receipts: Option<PathBuf>,
    pub scripted_challenger: bool,
    pub extra: Vec<String>,
    pub metadata: Value,
}
fn hash_json(v: &Value) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(v).unwrap()))
}
fn response_hash(trial: &Value) -> Result<String> {
    fn select(row: &Value, keys: &[&str]) -> Value {
        Value::Object(
            keys.iter()
                .filter_map(|k| row.get(*k).map(|v| ((*k).into(), v.clone())))
                .collect(),
        )
    }
    fn canonical(v: &Value) -> String {
        match v {
            Value::Object(map) => {
                let mut entries = map.iter().collect::<Vec<_>>();
                entries.sort_by_key(|(k, _)| *k);
                format!(
                    "{{{}}}",
                    entries
                        .into_iter()
                        .map(|(k, v)| format!("{}:{}", canonical(&json!(k)), canonical(v)))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
            Value::Array(a) => format!(
                "[{}]",
                a.iter().map(canonical).collect::<Vec<_>>().join(",")
            ),
            Value::Number(n) if n.is_f64() => {
                let s = format!("{:?}", n.as_f64().unwrap());
                if let Some((n, e)) = s.split_once('e') {
                    let ex: i32 = e.parse().unwrap();
                    format!("{n}e{ex:+03}")
                } else {
                    s
                }
            }
            Value::String(_) => {
                let mut out = String::new();
                for c in v.to_string().chars() {
                    if c.is_ascii() {
                        out.push(c);
                    } else {
                        for unit in c.encode_utf16(&mut [0; 2]) {
                            out.push_str(&format!("\\u{unit:04x}"));
                        }
                    }
                }
                out
            }
            _ => v.to_string(),
        }
    }
    let keys = [
        "bestWithinKind",
        "kindTemperature",
        "targetTemperature",
        "greedyTargetMix",
        "actorStartStage",
        "actorLastStage",
        "foundation",
        "spendingMacros",
        "draftPolicy",
        "strategyStage",
        "lineupPolicy",
        "lineupBias",
        "lineupSelector",
        "prepReversalPenalty",
        "prepStateRevisitPenalty",
        "optionResidual",
    ];
    let mut contender = select(&trial["contender"], &keys);
    for key in ["spendingBook", "learner"] {
        contender[key] = match &trial["contender"][key] {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_f64() != Some(0.),
            Value::String(s) => !s.is_empty(),
            _ => true,
        }
        .into();
    }
    let incumbent = trial["summary"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["id"] == "incumbent"))
        .ok_or("incumbent missing from timed response")?;
    let mut frame = json!({"pairPoints":trial["pairPoints"],"contender":contender});
    if let Some(v) = incumbent.get("bestWithinKind") {
        frame["controlBestWithinKind"] = v.clone();
    }
    if let Some(v) = incumbent.get("scriptedParticipation") {
        frame["scriptedParticipation"] = v.clone();
    }
    let result_fields = [
        "seed",
        "order",
        "opponentRounds",
        "criticForecasts",
        "actionAudit",
        "prefixHashes",
        "preFightBoards",
        "craftParity",
        "lineupDecisions",
        "nativeRL",
        "prepStateVisits",
    ];
    frame["results"] = Value::Array(
        trial["results"]
            .as_array()
            .ok_or("missing timed results")?
            .iter()
            .map(|g| select(g, &result_fields))
            .collect(),
    );
    Ok(format!("{:x}", Sha256::digest(canonical(&frame))))
}
impl Evaluation<'_> {
    fn shard(
        &self,
        config: &Config,
        seed: u64,
        per: u64,
        context: &Value,
    ) -> Result<(u64, Value, bool, bool, Option<Value>)> {
        let mut identity = context.clone();
        identity["seed"] = seed.into();
        identity["games"] = per.into();
        let cached = self
            .receipts
            .as_ref()
            .map(|folder| folder.join(format!("{}.json", hash_json(&identity))));
        if let Some(cache) = &cached
            && let Ok(row) = read(cache)
            && row["identity"] == identity
            && row["hash"] == hash_json(&row["trial"])
        {
            return Ok((
                seed,
                row["trial"].clone(),
                true,
                row["boat"].as_bool().unwrap_or(false),
                None,
            ));
        }
        let output = self.output.join(seed.to_string());
        fs::create_dir_all(&output).map_err(|e| e.to_string())?;
        let trial = output.join("validation.json");
        let control = if self.scripted {
            "--opponent"
        } else {
            "--rl-control"
        };
        let mut args = vec![
            format!(
                "{}={}",
                if self.scripted_challenger {
                    "--candidate"
                } else {
                    "--rl-eval"
                },
                self.candidate.display()
            ),
            format!("{control}={}", self.opponent.display()),
            format!("--seed={seed}"),
            format!("--validation-games={per}"),
            format!("--workers={}", self.workers),
            format!("--output={}", output.display()),
        ];
        if !self.scripted_challenger
            && !self.extra.iter().any(|a| a.starts_with("--rl-foundation="))
        {
            args.push("--rl-full-actions".into());
        }
        args.extend(self.extra.clone());
        if self.scripted {
            args.push("--capture-opponent-rounds".into());
        }
        if self.best {
            args.push("--rl-eval-best-within-kind".into())
        }
        if self.control_best {
            args.push("--rl-control-best-within-kind".into());
        }
        let mut boat = false;
        let mut timing = None;
        match self.cloud {
            Some(cloud) => match cloud.run_timed(
                &args,
                &trial,
                self.metadata.get("boatValidationTimingByShard").is_some(),
            ) {
                Ok((_, t)) => {
                    boat = true;
                    timing = t;
                }
                Err(e) if self.boat_only => return Err(e),
                Err(e) => {
                    eprintln!("Boat comparison shard {seed}: {e}");
                    run_worker(self.worker, &config.root, &args, true)?;
                }
            },
            None => {
                run_worker(self.worker, &config.root, &args, true)?;
            }
        }
        let trial = read(&trial)?["validation"]
            .get(0)
            .cloned()
            .ok_or("worker validation output missing trial")?;
        if let Some(cache) = &cached {
            put(
                cache,
                &json!({"identity":identity,"hash":hash_json(&trial),"boat":boat,"trial":trial}),
            )?;
        }
        if let Some(ref mut t) = timing {
            t["responseSha256"] = response_hash(&trial)?.into();
        }
        Ok((seed, trial, false, boat, timing))
    }
    fn compare(&self, config: &Config) -> Result<Value> {
        if self.games == 0
            || self.games_per_shard == 0
            || self.games % self.games_per_shard != 0
            || self.games_per_shard % 2 != 0
            || self.workers == 0
        {
            return Err("invalid mirror shard schedule".into());
        }
        let shards = self.games / self.games_per_shard;
        let per = self.games_per_shard;
        let candidate = digest(self.candidate)?;
        let opponent = digest(self.opponent)?;
        let binary = digest(self.worker)?;
        let context = json!({"worker":binary,"challenger":candidate,"control":opponent,"scripted":self.scripted,"bestWithinKind":self.best,"controlBestWithinKind":self.control_best,"scriptedChallenger":self.scripted_challenger,"extra":self.extra,"metadata":self.metadata});
        let next = AtomicUsize::new(0);
        let threads = if self.cloud.is_some() {
            shards
        } else {
            (self.budget / self.workers).max(1).min(shards)
        };
        let monitor = pac_fleet::live::Monitor::start(
            &config.root,
            "Evaluation",
            self.label.clone(),
            self.games,
        );
        let results = thread::scope(|scope| {
            let mut handles = vec![];
            for _ in 0..threads {
                handles.push(scope.spawn(|| {
                    let mut rows = vec![];
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= shards as usize {
                            break;
                        }
                        let offset = index as u64 * per / 2;
                        let seed = self.first + offset / 8 * 20000 + offset % 8;
                        let result = monitor
                            .job
                            .observe(|| self.shard(config, seed, per, &context));
                        if let Ok((_, _, cached, _, _)) = &result {
                            monitor.job.record(per, *cached);
                        }
                        rows.push((index, result));
                    }
                    rows
                }));
            }
            let mut rows = vec![];
            for h in handles {
                rows.extend(h.join().map_err(|_| "benchmark thread failed")?);
            }
            rows.sort_by_key(|r| r.0);
            rows.into_iter().map(|r| r.1).collect::<Result<Vec<_>>>()
        })?;
        let mut audits = super::audits::Audits::default();
        let mut pairs = BTreeMap::new();
        let mut placements = [0u64; 8];
        let mut by_stage = json!({});
        let mut by_pair = json!({});
        let mut remote = 0;
        let mut reused = 0;
        let mut reused_boat = 0;
        let mut timings = json!({});
        for (seed, trial, cached, boat, timing) in results {
            if let Some(row) = timing {
                timings[seed.to_string()] = row;
            }
            remote += boat as u64;
            reused += cached as u64;
            reused_boat += (cached && boat) as u64;
            let played = trial["results"].as_array().ok_or("missing results")?;
            let pts = trial["pairPoints"]
                .as_array()
                .ok_or("missing pair scores")?;
            if played.len() != per as usize || pts.len() != played.len() {
                return Err(format!("incomplete validation shard {seed}"));
            }
            for (i, two) in played.chunks_exact(2).enumerate() {
                let key = seed + 1000000 + i as u64;
                if two[0]["seed"] != key || two[1]["seed"] != key {
                    return Err(format!("mismatched mirror seeds for {seed}"));
                }
                let scores = pts[i * 2..i * 2 + 2]
                    .iter()
                    .map(|s| {
                        s.as_u64()
                            .filter(|v| *v <= 16)
                            .ok_or("invalid mirror points".to_string())
                    })
                    .collect::<Result<Vec<_>>>()?;
                if pairs
                    .insert(key, (scores[0] + scores[1]) as f64 / 32.)
                    .is_some()
                {
                    return Err("overlapping mirror seeds".into());
                }
                audits.add(key, two, &self.extra)?;
                let mut rounds = json!({});
                for game in two {
                    let order = game["order"].as_array().ok_or("missing placements")?;
                    if order.len() != 8
                        || order
                            .iter()
                            .filter(|x| x.as_str() == Some("challenger"))
                            .count()
                            != 4
                    {
                        return Err("expected four challenger seats and eight places".into());
                    }
                    for (j, id) in order.iter().enumerate() {
                        placements[j] += (id == "challenger") as u64;
                    }
                    if self.scripted {
                        let entries = game["opponentRounds"]
                            .as_array()
                            .ok_or("missing opponent rounds")?;
                        for row in entries {
                            let stage = row["stage"]
                                .as_u64()
                                .ok_or("missing round stage")?
                                .to_string();
                            let result = row["result"]
                                .as_str()
                                .ok_or("missing round result")?
                                .to_string();
                            increment(&mut by_stage[&stage], result.clone());
                            increment(&mut rounds[stage], result);
                        }
                    }
                }
                if self.scripted {
                    if rounds.as_object().unwrap().is_empty() {
                        return Err("no opponent rounds in mirror pair".into());
                    }
                    by_pair[key.to_string()] = rounds;
                }
            }
        }
        let vals = pairs.values().copied().collect::<Vec<_>>();
        let (score, low, high) = bootstrap::interval(&vals, 88831, 12000, 300, 11700);
        let mut r = json!({"label":self.label,"opponent":self.opponent.file_name().unwrap().to_string_lossy(),"opponentSha256":opponent,"checkpointSha256":candidate,"actionInterfaceSha256":digest(&config.root.join("full-match/room.ts"))?,"bestWithinKind":self.best,"controlBestWithinKind":self.control_best,"plannedGames":self.games,"firstSeed":self.first,"score":score,"interval95":[low,high],"games":self.games,"seedPairs":pairs.len(),"shards":shards,"boatShards":remote,"challengerPlacements":placements});
        if let Some(meta) = self.metadata.as_object() {
            for (k, v) in meta {
                r[k] = v.clone();
            }
        }
        if self.metadata.get("boatValidationTimingByShard").is_some() {
            r["boatValidationTimingByShard"] = timings;
        }
        if self.scripted_challenger {
            r["scriptedChallenger"] = true.into();
        }
        if self.scripted {
            r["scriptedControl"] = true.into();
            r["opponentRoundsByStage"] = by_stage;
            if self.detail {
                r["opponentRoundsByPair"] = by_pair;
            }
        }
        if self.detail {
            r["pairScores"] = json!(pairs);
        }
        if self.receipts.is_some() {
            r["reusedShards"] = reused.into();
            r["reusedBoatShards"] = reused_boat.into();
            r["newGames"] = ((shards - reused) * per).into();
            r["receiptNativeBundleSha256"] = binary.into();
        }
        audits.write(&mut r, self.detail)?;
        if digest(self.candidate)? != candidate || digest(self.opponent)? != opponent {
            return Err("benchmark policies changed during evaluation".into());
        }
        put(&self.output.join("report.json"), &r)?;
        monitor.finish();
        Ok(r)
    }
}
pub fn wave(
    config: &Config,
    dir: &Path,
    wave: u64,
    worker: &Path,
    cloud: Option<&Cloud>,
    boat_only: bool,
    budget: u64,
    quick: bool,
    craft_first: bool,
) -> Result<()> {
    let dist = dir.parent().unwrap();
    let candidate = dist.join(format!("checkpoint-{wave}.json"));
    let hash = digest(&candidate)?;
    if !quick && !craft_first && dist.join("incumbent.json").is_file() {
        let registry = read(&dist.join("incumbent.json"))?;
        let prior = PathBuf::from(
            registry["checkpoint"]
                .as_str()
                .ok_or("incumbent lacks checkpoint")?,
        );
        let control_hash = digest(&prior)?;
        if registry["checkpointSha256"] != control_hash {
            return Err("registered incumbent hash differs".into());
        }
        let number = registry["wave"].as_u64().ok_or("invalid incumbent wave")?;
        if control_hash != hash {
            let published = dir.join("versus-incumbent.json");
            if read(&published).map_or(true, |row| {
                row["checkpointSha256"] != hash
                    || row["opponentSha256"] != control_hash
                    || row["games"] != 128
            }) {
                let hex = format!(
                    "{:x}",
                    Sha256::digest(format!("{wave}:{hash}:{control_hash}"))
                );
                let first = 200000001 + u64::from_str_radix(&hex[..8], 16).unwrap() % 1800000000;
                let mut row = Evaluation {
                    candidate: &candidate,
                    opponent: &prior,
                    label: format!("Wave {number}"),
                    scripted: false,
                    best: true,
                    control_best: true,
                    games: 128,
                    games_per_shard: 16,
                    first,
                    workers: if cloud.is_some() { 16 } else { 2 },
                    budget,
                    output: dir.join(format!(
                        "incumbent-{number}-{}-{}",
                        &hash[..12],
                        &control_hash[..12]
                    )),
                    detail: true,
                    worker,
                    cloud,
                    boat_only,
                    receipts: None,
                    scripted_challenger: false,
                    extra: vec![],
                    metadata: Value::Null,
                }
                .compare(config)?;
                if read(&dist.join("incumbent.json"))?["checkpointSha256"] != control_hash {
                    return Err("incumbent changed during benchmark".into());
                }
                row["incumbentWave"] = number.into();
                put(&published, &row)?;
            }
        }
    }
    let settings = super::evaluate_craft::Settings {
        screen: if quick {
            super::evaluate_craft::Screen::Quick
        } else if craft_first {
            super::evaluate_craft::Screen::First
        } else {
            super::evaluate_craft::Screen::Full
        },
        pool: cloud.map(|_| PathBuf::new()),
        boat_only,
        budget: Some(budget),
        ..Default::default()
    };
    super::evaluate_craft::evaluate(config, dir, wave, &settings, |r| {
        Evaluation {
            candidate: r.candidate,
            opponent: r.craft,
            label: "Craft".into(),
            scripted: true,
            best: true,
            control_best: false,
            games: r.games,
            games_per_shard: r.per,
            first: 94431001,
            workers: r.workers,
            budget,
            output: r.output.to_owned(),
            detail: true,
            worker,
            cloud,
            boat_only,
            receipts: r.receipts.map(Path::to_owned),
            scripted_challenger: false,
            extra: vec![],
            metadata: Value::Null,
        }
        .compare(config)?;
        fs::read_to_string(r.output.join("report.json")).map_err(|e| e.to_string())
    })
}

pub fn cli(config: &Config, args: &[String], probe: bool) -> Result<()> {
    if args.len() < 3 {
        return Err(
            "compare-checkpoints CHALLENGER INCUMBENT OUTPUT --label LABEL --first-seed N".into(),
        );
    }
    let candidate = Path::new(&args[0])
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let opponent = Path::new(&args[1])
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let output = std::path::absolute(&args[2]).map_err(|e| e.to_string())?;
    let worker = std::env::var_os("PAC_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| config.root.join("sim-rs/target/release/pac-worker"));
    let mut rows = BTreeMap::new();
    let mut pools = vec![];
    let mut i = 3;
    let switches = [
        "--best-within-kind",
        "--control-best-within-kind",
        "--scripted-control",
        "--scripted-challenger",
        "--pair-details",
        "--boat-only",
        "--boat-dynamic-shards",
        "--boat-retained-validation",
        "--boat-validation-timing",
        "--action-audit",
        "--board-audit",
        "--prep-reversal-audit",
        "--capture-prep-state-visits",
        "--craft-parity",
        "--critic-audit",
        "--critic-features",
        "--foundation-lineup",
        "--foundation-lineup-selector",
    ];
    let options = [
        "--label",
        "--first-seed",
        "--games",
        "--shards",
        "--workers-per-shard",
        "--local-worker-budget",
        "--shard-receipts",
        "--boat-pool",
        "--boat-shards-per-vm",
        "--spending-book",
        "--foundation",
        "--foundation-strategy-stage",
        "--foundation-lineup-bias",
        "--option-residual-mode",
        "--option-residual-early",
        "--option-residual-late",
        "--native-bundle",
        "--challenger-start-stage",
        "--challenger-last-stage",
        "--challenger-kind-temperature",
        "--challenger-target-temperature",
        "--challenger-greedy-target-mix",
        "--challenger-prep-reversal-penalty",
        "--challenger-prep-state-revisit-penalty",
        "--scripted-participation",
    ];
    while i < args.len() {
        let (a, val) = args[i]
            .split_once('=')
            .map_or((args[i].as_str(), None), |(a, b)| (a, Some(b)));
        i += 1;
        if switches.contains(&a) {
            rows.insert(a, "1");
        } else if options.contains(&a) {
            let v = if let Some(v) = val {
                v
            } else {
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{a} needs a value"))?
                    .as_str();
                i += 1;
                v
            };
            if a == "--boat-pool" {
                pools.push(v);
            } else {
                rows.insert(a, v);
            }
        } else {
            return Err(format!("unsupported comparison option {a}"));
        }
    }
    let flag = |k: &str| rows.contains_key(k);
    let n = |k: &str, default: u64| {
        rows.get(k).map_or(Ok(default), |s| {
            s.parse().map_err(|_| format!("{k} requires an integer"))
        })
    };
    let label = rows.get("--label").ok_or("missing --label")?.to_string();
    let first = n("--first-seed", u64::MAX)?;
    if first == u64::MAX {
        return Err("missing --first-seed".into());
    }
    let games = n("--games", 128)?;
    let shards = n("--shards", 8)?;
    if shards == 0 || games == 0 || games % shards != 0 {
        return Err("incomplete comparison shard schedule".into());
    }
    let mut meta = json!({});
    if flag("--boat-validation-timing") {
        if !flag("--boat-only") || pools.is_empty() {
            return Err(
                "Boat validation timing requires Boat-only comparison with registered workers"
                    .into(),
            );
        }
        meta["boatValidationTimingByShard"] = json!({});
    }
    if flag("--boat-retained-validation") {
        meta["boatRetainedValidation"] = true.into();
    }
    let mut extra = vec![];
    for (k, worker_key, metadata_key) in [
        (
            "--challenger-start-stage",
            "--rl-eval-start-stage",
            "challengerStartStage",
        ),
        (
            "--challenger-last-stage",
            "--rl-eval-last-stage",
            "challengerLastStage",
        ),
        (
            "--challenger-kind-temperature",
            "--rl-eval-kind-temperature",
            "challengerKindTemperature",
        ),
        (
            "--challenger-target-temperature",
            "--rl-eval-target-temperature",
            "challengerTargetTemperature",
        ),
        (
            "--challenger-greedy-target-mix",
            "--rl-eval-greedy-target-mix",
            "challengerGreedyTargetMix",
        ),
        (
            "--challenger-prep-reversal-penalty",
            "--rl-prep-reversal-penalty",
            "challengerPrepReversalPenalty",
        ),
        (
            "--challenger-prep-state-revisit-penalty",
            "--rl-eval-prep-state-revisit-penalty",
            "challengerPrepStateRevisitPenalty",
        ),
        (
            "--scripted-participation",
            "--scripted-participation",
            "scriptedParticipation",
        ),
    ] {
        if let Some(v) = rows.get(k) {
            let value = serde_json::from_str::<Value>(v).map_err(|e| e.to_string())?;
            if !value.is_number() {
                return Err(format!("invalid {k}"));
            }
            meta[metadata_key] = value;
            extra.push(format!("{worker_key}={v}"));
        }
    }
    if let Some(book) = rows.get("--spending-book") {
        let p = Path::new(book).canonicalize().map_err(|e| e.to_string())?;
        meta["spendingBookSha256"] = digest(&p)?.into();
        extra.push(format!("--spending-book={}", p.display()));
    }
    for (key, option) in [
        ("--action-audit", "--capture-action-audit"),
        ("--board-audit", "--capture-board-audit"),
        ("--prep-reversal-audit", "--capture-prep-reversals"),
        ("--capture-prep-state-visits", "--capture-prep-state-visits"),
        ("--craft-parity", "--capture-craft-parity"),
    ] {
        if flag(key) {
            extra.push(option.into());
        }
    }
    if flag("--critic-features") && (!flag("--critic-audit") || !flag("--pair-details")) {
        return Err("critic features require critic audit and pair details".into());
    }
    if flag("--critic-audit") {
        extra.push(if flag("--critic-features") {
            "--capture-critic-features".into()
        } else {
            "--capture-critic".into()
        });
    }
    if let Some(foundation) = rows.get("--foundation") {
        let path = Path::new(foundation)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        meta["foundationSha256"] = digest(&path)?.into();
        extra.push(format!("--rl-foundation={}", path.display()));
        if flag("--foundation-lineup") {
            let bias = rows.get("--foundation-lineup-bias").unwrap_or(&"0.7");
            extra.extend([
                "--rl-foundation-lineup".into(),
                format!("--rl-lineup-bias={bias}"),
            ]);
            meta["foundationLineup"] = true.into();
            meta["lineupBias"] = serde_json::from_str(bias).map_err(|e| e.to_string())?;
            if flag("--foundation-lineup-selector") {
                extra.push("--rl-lineup-selector".into());
                meta["lineupSelector"] = true.into();
            }
        } else {
            extra.push("--rl-spending-macros".into());
            let stage = n("--foundation-strategy-stage", 0)?;
            if stage > 0 {
                extra.push(format!("--rl-foundation-strategy-stage={stage}"));
                meta["foundationStrategyStage"] = stage.into();
            } else {
                extra.push("--rl-draft-policy".into());
            }
        }
    }
    let worker = if let Some(bundle) = rows.get("--native-bundle") {
        PathBuf::from(bundle)
    } else {
        worker
    };
    if flag("--native-bundle") {
        meta["nativeBundleSha256"] = digest(&worker)?.into();
    }
    if let Some(mode) = rows.get("--option-residual-mode") {
        if !matches!(*mode, "target" | "joint")
            || !flag("--best-within-kind")
            || !flag("--native-bundle")
        {
            return Err("option residual requires ranked validation, a native executable and a supported mode".into());
        }
        let mut residual = json!({"mode":mode});
        extra.push(format!("--rl-eval-option-residual-mode={mode}"));
        for name in ["early", "late"] {
            let key = format!("--option-residual-{name}");
            let path = Path::new(
                *rows
                    .get(key.as_str())
                    .ok_or("option residual requires both weights")?,
            )
            .canonicalize()
            .map_err(|e| e.to_string())?;
            residual[name] = digest(&path)?.into();
            extra.push(format!(
                "--rl-eval-option-residual-{name}={}",
                path.display()
            ));
        }
        meta["optionResidual"] = residual;
    }
    let scripted_challenger = flag("--scripted-challenger");
    let scripted = flag("--scripted-control");
    let best = flag("--best-within-kind");
    let control_best = flag("--control-best-within-kind");
    let mut check = vec![
        "--supports".into(),
        format!(
            "{}={}",
            if scripted_challenger {
                "--candidate"
            } else {
                "--rl-eval"
            },
            candidate.display()
        ),
        format!(
            "{}={}",
            if scripted {
                "--opponent"
            } else {
                "--rl-control"
            },
            opponent.display()
        ),
        format!("--seed={first}"),
        format!("--validation-games={}", games / shards),
        format!("--output={}", output.display()),
    ];
    if !scripted_challenger {
        check.push("--rl-full-actions".into());
    }
    if scripted {
        check.push("--capture-opponent-rounds".into());
    }
    if best {
        check.push("--rl-eval-best-within-kind".into());
    }
    if control_best {
        check.push("--rl-control-best-within-kind".into());
    }
    check.extend(extra.clone());
    run_worker(&worker, &config.root, &check, false)?;
    if probe {
        return Ok(());
    }
    let mut workers = vec![];
    for path in pools {
        let r = read(Path::new(path))?;
        let mut entries = r["workers"]
            .as_object()
            .ok_or("invalid worker pool")?
            .iter()
            .collect::<Vec<_>>();
        entries.sort_by_key(|(i, _)| i.parse::<usize>().unwrap_or(0));
        for (_, id) in entries {
            let id = id.as_str().ok_or("invalid worker id")?.to_owned();
            if !workers.contains(&id) {
                workers.push(id)
            }
        }
    }
    let boat_only = flag("--boat-only");
    if boat_only && workers.is_empty() {
        return Err("Boat-only comparison requires registered workers".into());
    }
    let mut cloud = None;
    if !workers.is_empty() {
        let lanes = n("--boat-shards-per-vm", 1)? as usize;
        let concurrency = (shards as usize).min(workers.len() * lanes);
        if flag("--boat-dynamic-shards") {
            meta["boatWorkers"] = concurrency.div_ceil(lanes).into();
        }
        if lanes > 1 {
            meta["boatValidationLanes"] = concurrency.into();
        }
        let start = super::boat::WaveStart {
            persistent_stream: false,
            workers,
            shared: true,
            prepaid: 0,
            journal: output.join("boat-reservations.json"),
        };
        let mut c = Cloud::open(
            config.clone(),
            &output,
            shards as usize,
            n("--boat-shards-per-vm", 1)? as usize,
            start,
        )?;
        c.retained = flag("--boat-retained-validation");
        c.cache = true;
        cloud = Some(c);
    }
    let v = Evaluation {
        candidate: &candidate,
        opponent: &opponent,
        output,
        label,
        first,
        games,
        games_per_shard: games / shards,
        workers: n("--workers-per-shard", 2)?,
        budget: n("--local-worker-budget", 16)?,
        scripted,
        best,
        control_best,
        detail: flag("--pair-details"),
        worker: &worker,
        cloud: cloud.as_ref(),
        boat_only,
        receipts: rows.get("--shard-receipts").map(PathBuf::from),
        scripted_challenger,
        extra,
        metadata: meta,
    }
    .compare(config)?;
    println!("{v}");
    Ok(())
}
