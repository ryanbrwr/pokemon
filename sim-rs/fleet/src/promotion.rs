//! Native checkpoint-incumbent and select-training-parent commands.
use pac_fleet::{
    bootstrap,
    process::{Result, digest, write_atomic},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
fn read(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| e.to_string())
}
fn write(path: &Path, v: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}
fn path(v: &Value) -> Result<PathBuf> {
    Ok(PathBuf::from(v.as_str().ok_or("missing checkpoint path")?))
}
fn matches_checkpoint(reg: &Value) -> Result<PathBuf> {
    let p = path(&reg["checkpoint"])?;
    if reg["checkpointSha256"] != digest(&p)? {
        return Err("protected checkpoint changed".into());
    }
    Ok(p)
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(v) => v.as_f64() != Some(0.),
        Value::String(v) => !v.is_empty(),
        Value::Object(v) => !v.is_empty(),
        Value::Array(v) => !v.is_empty(),
    }
}
const SETTINGS: &str = "opponentSha256 checkpointSha256 actionInterfaceSha256 bestWithinKind controlBestWithinKind scriptedControl challengerStartStage challengerLastStage challengerKindTemperature challengerTargetTemperature challengerGreedyTargetMix challengerPrepReversalPenalty challengerPrepStateRevisitPenalty optionResidual nativeBundleSha256 scriptedChallenger foundationSha256 foundationStrategyStage foundationLineup lineupBias lineupSelector spendingBookSha256";
fn combine(reports: &[Value]) -> Result<Value> {
    let first = reports
        .first()
        .ok_or("replacing the incumbent requires a mirrored result")?;
    if reports.len() == 1 {
        return Ok(first.clone());
    }
    let mut seeds = HashSet::new();
    let mut values = vec![];
    let mut starts = vec![];
    let mut shards = 0;
    for r in reports {
        if SETTINGS.split_whitespace().any(|k| r[k] != first[k]) {
            return Err("reports differ in settings".into());
        }
        let pairs = r["pairScores"]
            .as_object()
            .ok_or("missing matched seed scores")?;
        if pairs.is_empty() || r["games"] != pairs.len() * 2 {
            return Err("invalid matched game count".into());
        }
        let mut sum = 0.;
        for (seed, p) in pairs {
            let n = p.as_f64().ok_or("invalid pair score")?;
            if !(0.0..=1.0).contains(&n) || (n * 32.).fract() != 0. || !seeds.insert(seed) {
                return Err("invalid or duplicate pair score".into());
            }
            values.push(n);
            sum += n
        }
        if r["score"].as_f64() != Some(sum / pairs.len() as f64) {
            return Err("invalid mean pair score".into());
        }
        starts.push(r.get("firstSeed").ok_or("missing first seed")?);
        shards += r["boatShards"].as_u64().ok_or("missing shard count")?
    }
    let (score, low, high) = bootstrap::interval(&values, 88831, 12000, 300, 11700);
    let mut v = json!({});
    for k in SETTINGS.split_whitespace().chain(["label"]) {
        if let Some(x) = first.get(k) {
            v[k] = x.clone()
        }
    }
    v["games"] = json!(values.len() * 2);
    v["seedPairs"] = json!(values.len());
    v["score"] = json!(score);
    v["interval95"] = json!([low, high]);
    v["firstSeeds"] = json!(starts);
    v["boatShards"] = json!(shards);
    Ok(v)
}
pub fn incumbent(args: &[String]) -> Result<Value> {
    let mut paths = vec![];
    let mut wave = None;
    let mut reports = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--wave" => {
                wave = Some(
                    it.next()
                        .ok_or("missing wave")?
                        .parse::<i64>()
                        .map_err(|e| e.to_string())?,
                )
            }
            "--report" => reports.push(read(Path::new(it.next().ok_or("missing report")?))?),
            _ if a.starts_with("--") => return Err(format!("unsupported option {a}")),
            _ => paths.push(Path::new(a)),
        }
    }
    if paths.len() != 2 {
        return Err("provide registry and checkpoint".into());
    }
    let wave = wave.ok_or("missing wave")?;
    let registry = paths[0];
    let candidate = fs::canonicalize(paths[1]).map_err(|e| e.to_string())?;
    let hash = digest(&candidate)?;
    fs::create_dir_all(registry.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(registry.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let previous = registry.is_file();
    let mut r = Value::Null;
    if previous {
        let reg = read(registry)?;
        matches_checkpoint(&reg)?;
        r = combine(&reports)?;
        let games = r["games"].as_u64().ok_or("missing game count")?;
        if r["opponentSha256"]!=reg["checkpointSha256"]||r["checkpointSha256"]!=hash||games<128||r["seedPairs"].as_u64().and_then(|x|x.checked_mul(2))!=Some(games)||r["bestWithinKind"]!=true||r["controlBestWithinKind"]!=true||
 "challengerStartStage challengerLastStage challengerPrepReversalPenalty challengerPrepStateRevisitPenalty optionResidual nativeBundleSha256 scriptedControl scriptedChallenger foundationSha256 spendingBookSha256".split_whitespace().any(|k|truth(&r[k])){return Err("invalid mirrored promotion protocol".into())}
        let lo = r["interval95"][0].as_f64().ok_or("missing lower bound")?;
        let hi = r["interval95"][1].as_f64().ok_or("missing upper bound")?;
        let score = r["score"].as_f64().ok_or("missing score")?;
        if !(0. <= lo && lo <= score && score <= hi && hi <= 1.) {
            return Err("invalid mirrored confidence interval".into());
        }
        if lo <= 0.5 {
            return Ok(
                json!({"promoted":false,"incumbentWave":reg["wave"],"challengerWave":wave,"score":score,"interval95":[lo,hi]}),
            );
        }
    } else if !reports.is_empty() {
        return Err("initialize incumbent before evaluation".into());
    }
    write(
        registry,
        &json!({"wave":wave,"checkpoint":candidate,"checkpointSha256":hash,"bestWithinKind":true,"promotion":r}),
    )?;
    Ok(json!({"promoted":previous,"incumbentWave":wave,"initialized":!previous}))
}
fn schedule(report: &Path, r: &Value) -> Result<Vec<i64>> {
    let n = r["seedPairs"].as_u64().ok_or("missing seed pairs")? as i64;
    if let Some(start) = r["firstSeed"].as_i64() {
        return Ok((0..n).map(|i| start + 20000 * (i / 8) + i % 8).collect());
    }
    let parent = report.parent().unwrap_or(Path::new("."));
    let starts: Vec<i64> = fs::read_dir(parent)
        .map_err(|e| e.to_string())?
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension()?.to_str()? == "log")
                .then(|| p.file_stem()?.to_str()?.parse().ok())
                .flatten()
        })
        .collect();
    if starts.is_empty() || n % starts.len() as i64 != 0 {
        return Err("invalid seed schedule".into());
    }
    let mut seeds: Vec<_> = starts
        .iter()
        .flat_map(|s| (0..n / starts.len() as i64).map(move |i| s + i))
        .collect();
    seeds.sort();
    seeds.dedup();
    if seeds.len() != n as usize {
        return Err("duplicate seed pairs".into());
    }
    Ok(seeds)
}
pub fn parent(args: &[String]) -> Result<Value> {
    let mut paths = vec![];
    let mut candidates = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--candidate" {
            candidates.push((
                it.next()
                    .ok_or("missing wave")?
                    .parse::<i64>()
                    .map_err(|e| e.to_string())?,
                Path::new(it.next().ok_or("missing report")?),
            ))
        } else {
            paths.push(Path::new(a))
        }
    }
    if paths.len() != 2 || candidates.is_empty() {
        return Err("provide incumbent, output and at least one candidate".into());
    }
    let reg = read(paths[0])?;
    let mut selected = matches_checkpoint(&reg)?;
    let parent = paths[0].parent().unwrap_or(Path::new("."));
    let mut chosen = reg["wave"].as_i64().ok_or("missing incumbent wave")?;
    let mut best = 0.5;
    let mut source = None;
    let mut protocol = None;
    for (wave, report) in candidates {
        let r = read(report)?;
        let checkpoint = parent.join(format!("checkpoint-{wave}.json"));
        let score = r["score"].as_f64().ok_or("missing score")?;
        if r["games"] != 128
            || r["seedPairs"] != 64
            || r["opponentSha256"] != reg["checkpointSha256"]
            || r["checkpointSha256"] != digest(&checkpoint)?
            || r["bestWithinKind"] != true
            || r["controlBestWithinKind"] != true
            || !(0.0..=1.0).contains(&score)
        {
            return Err(format!("invalid screening result for wave {wave}"));
        }
        let signature = (schedule(report, &r)?, r["actionInterfaceSha256"].clone());
        if protocol.as_ref().is_some_and(|p| p != &signature) {
            return Err("different mirrored schedule or action interface".into());
        }
        protocol = Some(signature);
        if score > best {
            best = score;
            chosen = wave;
            source = Some(fs::canonicalize(report).map_err(|e| e.to_string())?);
            selected = checkpoint
        }
    }
    let plan = parent.join(format!("wave-{chosen}/local-plan.json"));
    let settings = if plan.is_file() {
        read(&plan)?
    } else {
        Value::Null
    };
    let v = json!({"wave":chosen,"checkpoint":fs::canonicalize(&selected).map_err(|e|e.to_string())?,"checkpointSha256":digest(&selected)?,"incumbentWave":reg["wave"],"screeningScore":best,"screeningReport":source,"decisionTrace":settings.get("decisionTrace").cloned().unwrap_or(json!(1))});
    write(paths[1], &v)?;
    Ok(v)
}
fn read_optional(p: &Path) -> Result<Value> {
    if p.try_exists().map_err(|e| e.to_string())? {
        read(p)
    } else {
        Ok(Value::Null)
    }
}
fn matched(v: &Value, challenger: &str, opponent: &str) -> bool {
    let games = v["games"].as_u64().unwrap_or(0);
    v["checkpointSha256"]==challenger&&v["opponentSha256"]==opponent&&games>=128&&v["seedPairs"].as_u64().and_then(|n|n.checked_mul(2))==Some(games)&&v["bestWithinKind"]==true&&v["controlBestWithinKind"]==true&&
 "scriptedControl scriptedChallenger foundationSha256 spendingBookSha256 challengerStartStage challengerLastStage challengerPrepReversalPenalty challengerPrepStateRevisitPenalty optionResidual nativeBundleSha256".split_whitespace().all(|k|!truth(&v[k]))
}
fn reverse(mut r: Value, name: &str) -> Result<Value> {
    let num = |v: &Value| {
        v.as_f64()
            .ok_or("invalid mirrored numeric value".to_string())
    };
    let games = num(&r["games"])?;
    let first = r["checkpointSha256"].clone();
    r["checkpointSha256"] = r["opponentSha256"].clone();
    r["opponentSha256"] = first;
    r["score"] = json!(1. - num(&r["score"])?);
    r["interval95"] = json!([
        1. - num(&r["interval95"][1])?,
        1. - num(&r["interval95"][0])?
    ]);
    for v in r["challengerPlacements"]
        .as_array_mut()
        .ok_or("missing placements")?
    {
        *v = json!((games - num(v)?) as i64)
    }
    for v in r["pairScores"]
        .as_object_mut()
        .ok_or("missing pair scores")?
        .values_mut()
    {
        *v = json!(1. - num(v)?)
    }
    r["opponent"] = json!(name);
    r["reversedFromCheckpoint"] = json!(name);
    Ok(r)
}
pub fn evaluate_incumbent(config: &pac_fleet::boat::Config, args: &[String]) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let mut it = args.iter();
    let mut wave = None;
    let mut pool = false;
    let mut shard_size = 8;
    let mut explicit_size = false;
    let mut dynamic = false;
    let mut only = false;
    let mut retained = false;
    let mut per_vm = 1;
    let mut forwarded = vec![];
    while let Some(a) = it.next() {
        match a.as_str() {
            "--boat-pool"
            | "--local-worker-budget"
            | "--boat-games-per-shard"
            | "--boat-shards-per-vm" => {
                let v = it.next().ok_or("missing option value")?;
                if a == "--boat-games-per-shard" {
                    shard_size = v.parse::<usize>().map_err(|e| e.to_string())?;
                    explicit_size = true
                } else {
                    pool |= a == "--boat-pool";
                    if a == "--boat-shards-per-vm" {
                        per_vm = v.parse::<usize>().map_err(|e| e.to_string())?
                    }
                    forwarded.extend([a.clone(), v.clone()]);
                }
            }
            "--boat-dynamic-shards" | "--boat-only" | "--boat-retained-validation" => {
                dynamic |= a == "--boat-dynamic-shards";
                only |= a == "--boat-only";
                retained |= a == "--boat-retained-validation";
                forwarded.push(a.clone())
            }
            _ if wave.is_none() => wave = Some(a.parse::<i64>().map_err(|e| e.to_string())?),
            _ => return Err(format!("unsupported option {a}")),
        }
    }
    if explicit_size && (!dynamic || !matches!(shard_size, 8 | 16))
        || (dynamic || retained) && !(only && pool)
        || !matches!(per_vm, 1 | 2)
        || per_vm == 2 && (!retained || !dynamic || shard_size != 8)
    {
        return Err("invalid Boat shard settings".into());
    }
    let wave = wave.ok_or("missing wave number")?;
    let dist = config.root.join(".full-build/distributed-rl");
    let folder = dist.join(format!("wave-{wave}"));
    let checkpoint = dist.join(format!("checkpoint-{wave}.json"));
    let reg = dist.join("incumbent.json");
    let pubpath = folder.join("versus-incumbent.json");
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("incumbent-benchmark.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    for _ in 0..3 {
        let record = read(&reg)?;
        let opp = matches_checkpoint(&record)?;
        let a = digest(&checkpoint)?;
        let b = digest(&opp)?;
        let incumbent = record["wave"].as_i64().ok_or("missing incumbent wave")?;
        if a == b {
            return Ok(json!({"incumbentWave":incumbent}));
        }
        let mut existing = None;
        for p in [&pubpath, &folder.join("previous.json")] {
            let r = read_optional(p)?;
            if matched(&r, &a, &b) {
                existing = Some(r);
                break;
            }
        }
        if existing.is_none() {
            let r = read_optional(&dist.join(format!("wave-{incumbent}/versus-incumbent.json")))?;
            if matched(&r, &b, &a)
                && r["challengerPlacements"]
                    .as_array()
                    .is_some_and(|v| v.len() == 8)
                && r["pairScores"]
                    .as_object()
                    .is_some_and(|v| Some(v.len() as u64) == r["seedPairs"].as_u64())
            {
                existing = Some(reverse(
                    r,
                    opp.file_name()
                        .and_then(|s| s.to_str())
                        .ok_or("invalid checkpoint path")?,
                )?)
            }
        }
        if existing.is_none() {
            let output = folder.join(format!("incumbent-{incumbent}-{}-{}", &a[..12], &b[..12]));
            let bytes = Sha256::digest(format!("{wave}:{a}:{b}").as_bytes());
            let seed = 200000001 + u32::from_be_bytes(bytes[..4].try_into().unwrap()) % 1800000000;
            let mut flags = vec![
                checkpoint.display().to_string(),
                opp.display().to_string(),
                output.display().to_string(),
                "--label".into(),
                format!("Wave {incumbent}"),
                "--first-seed".into(),
                seed.to_string(),
                "--games".into(),
                "128".into(),
                "--shards".into(),
                (if dynamic { 128 / shard_size } else { 8 }).to_string(),
                "--workers-per-shard".into(),
                (if pool { "16" } else { "2" }).into(),
                "--best-within-kind".into(),
                "--control-best-within-kind".into(),
                "--pair-details".into(),
            ];
            flags.extend_from_slice(&forwarded);
            super::benchmark::cli(config, &flags, false)?;
            existing = Some(read(&output.join("report.json"))?)
        }
        let mut r = existing.unwrap();
        if !matched(&r, &a, &b) {
            return Err("evaluation protocol differs from incumbent comparison".into());
        }
        if digest(&checkpoint)? != a || read(&reg)?["checkpointSha256"] != b {
            continue;
        }
        r["incumbentWave"] = json!(incumbent);
        r["label"] = json!(format!("Wave {incumbent}"));
        write(&pubpath, &r)?;
        return Ok(json!({"report":pubpath,"score":r["score"]}));
    }
    Err("checkpoint changed repeatedly during incumbent evaluation".into())
}
pub fn compare_league(args: &[String]) -> Result<Value> {
    let mut it = args.iter();
    let mut paths = vec![];
    let mut opponents = vec![];
    let mut seed = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--seed" => {
                seed = Some(
                    it.next()
                        .ok_or("missing seed")?
                        .parse::<i64>()
                        .map_err(|e| e.to_string())?,
                )
            }
            "--opponents" => {
                for _ in 0..4 {
                    opponents.push(
                        fs::canonicalize(it.next().ok_or("missing opponent")?)
                            .map_err(|e| e.to_string())?,
                    )
                }
            }
            _ => paths.push(Path::new(a)),
        }
    }
    if paths.len() != 4 || opponents.iter().collect::<HashSet<_>>().len() != 4 {
        return Err("provide two checkpoints, pool, output and four distinct opponents".into());
    }
    let seed = seed.ok_or("missing comparison seed")?;
    let [league, control, pool, output] = paths[..] else {
        unreachable!()
    };
    let pool = read(pool)?;
    let mut machines = vec![];
    for m in pool["workers"]
        .as_object()
        .ok_or("missing registered workers")?
        .values()
    {
        if !machines.contains(m) {
            machines.push(m.clone())
        }
    }
    if machines.len() < 64 {
        return Err("eight comparisons require eight workers each".into());
    }
    let reports = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..8)
            .map(|j| {
                let opponent = &opponents[j / 2];
                let group = &machines[j * 8..(j + 1) * 8];
                let root = &pool["directory"];
                scope.spawn(move || -> Result<Value> {
                    let arm = if j % 2 == 0 { "league" } else { "control" };
                    let stem = opponent
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .ok_or("invalid opponent path")?;
                    let folder = output.join(format!("{arm}-{}-vs-{stem}", j / 2 + 1));
                    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                    let mut workers = json!({});
                    for (i, m) in group.iter().enumerate() {
                        workers[i.to_string()] = m.clone()
                    }
                    let pool_file = folder.join("pool.json");
                    write(&pool_file, &json!({"directory":root,"workers":workers}))?;
                    let log = fs::File::create(folder.join("comparison.log"))
                        .map_err(|e| e.to_string())?;
                    let status = std::process::Command::new(
                        std::env::current_exe().map_err(|e| e.to_string())?,
                    )
                    .arg("compare-checkpoints")
                    .arg(if j % 2 == 0 { league } else { control })
                    .arg(opponent)
                    .arg(&folder)
                    .args([
                        "--label",
                        stem,
                        "--first-seed",
                        &(seed + (j / 2) as i64 * 200000).to_string(),
                        "--games",
                        "32",
                        "--shards",
                        "8",
                        "--boat-pool",
                    ])
                    .arg(pool_file)
                    .args([
                        "--best-within-kind",
                        "--control-best-within-kind",
                        "--pair-details",
                        "--boat-only",
                    ])
                    .stdout(log.try_clone().map_err(|e| e.to_string())?)
                    .stderr(log)
                    .status()
                    .map_err(|e| e.to_string())?;
                    if !status.success() {
                        return Err(format!("comparison failed for {arm} against {stem}"));
                    }
                    read(&folder.join("report.json"))
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().map_err(|_| "comparison thread panicked")?)
            .collect::<Result<Vec<_>>>()
    })?;
    let mut used = HashSet::new();
    let mut groups = vec![];
    let mut rows = vec![];
    for pair in reports.chunks_exact(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let l = a["pairScores"].as_object().ok_or("missing scores")?;
        let r = b["pairScores"]
            .as_object()
            .ok_or("missing control scores")?;
        if l.len() != 16
            || r.len() != 16
            || a["opponentSha256"] != b["opponentSha256"]
            || a["actionInterfaceSha256"] != b["actionInterfaceSha256"]
        {
            return Err("different held-out schedules".into());
        }
        let mut keys: Vec<_> = l.keys().collect();
        keys.sort();
        let mut group = vec![];
        for k in keys {
            if !used.insert(k.clone()) {
                return Err("duplicate league seed".into());
            }
            group.push(
                l[k].as_f64().ok_or("bad score")?
                    - r.get(k)
                        .and_then(Value::as_f64)
                        .ok_or("missing control score")?,
            )
        }
        groups.push(group);
        rows.push(json!({"opponent":a["label"],"opponentSha256":a["opponentSha256"],"league":a["score"],"control":b["score"]}));
    }
    let (difference, interval) = bootstrap::stratified_interval(&groups);
    let mean = |k: &str| -> Result<f64> {
        Ok(rows
            .iter()
            .map(|r| r[k].as_f64().ok_or("missing score"))
            .collect::<std::result::Result<Vec<_>, _>>()?
            .iter()
            .sum::<f64>()
            / rows.len() as f64)
    };
    let summary = json!({"gamesPerArm":used.len()*2,"opponents":rows,"league":mean("league")?,"control":mean("control")?,"leagueSha256":digest(league)?,"controlSha256":digest(control)?,"difference":difference,"interval95":interval});
    write(&output.join("report.json"), &summary)?;
    Ok(summary)
}
