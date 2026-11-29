//! Frozen final-board capture and matched-seed comparisons.
use crate::search_pilot::Staging;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use pac_fleet::{
    boat::Config,
    bootstrap::means,
    process::{Result, digest, write_atomic},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
const GROUPS: [u64; 2] = [68318301, 68338301];

fn read(p: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
fn save(p: &Path, v: &Value) -> Result<()> {
    let mut b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    b.push(b'\n');
    write_atomic(p, &b)
}
fn rows(v: &Value) -> Result<&Vec<Value>> {
    v["results"].as_array().ok_or("missing final games".into())
}
fn boards(g: &Value) -> Result<&Vec<Value>> {
    g["finalBoards"]
        .as_array()
        .ok_or("missing final boards".into())
}
fn scalar(v: &Value) -> Result<f64> {
    v.as_f64().ok_or("invalid final board measurement".into())
}
fn average(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}
fn load(folder: &Path) -> Result<BTreeMap<u64, [f64; 2]>> {
    let mut pairs: BTreeMap<u64, Vec<[f64; 2]>> = BTreeMap::new();
    for entry in fs::read_dir(folder).map_err(|e| e.to_string())? {
        let p = entry.map_err(|e| e.to_string())?.path();
        if !p.file_name().is_some_and(|n| {
            n.to_string_lossy().starts_with("validation-") && n.to_string_lossy().ends_with(".json")
        }) {
            continue;
        }
        for g in rows(&read(&p)?["validation"][0])? {
            let b = boards(g)?;
            let team = |name: &str| b.iter().filter(|x| x["policy"] == name).collect::<Vec<_>>();
            let left = team("challenger");
            let right = team("incumbent");
            let mut places = b
                .iter()
                .map(|b| b["place"].as_u64().unwrap_or(0))
                .collect::<Vec<_>>();
            places.sort();
            if left.len() != 4 || right.len() != 4 || places != (1..=8).collect::<Vec<_>>() {
                return Err("invalid final placements".into());
            }
            let wins = left
                .iter()
                .map(|a| {
                    right
                        .iter()
                        .filter(|b| a["place"].as_u64() < b["place"].as_u64())
                        .count()
                })
                .sum::<usize>();
            let nine = left
                .iter()
                .filter(|b| b["side"]["level"].as_u64().unwrap_or(0) >= 9)
                .count();
            pairs
                .entry(g["seed"].as_u64().ok_or("missing seed")?)
                .or_default()
                .push([wins as f64 / 16., nine as f64 / 4.]);
        }
    }
    if pairs.len() < 4 || pairs.values().any(|v| v.len() != 2) {
        return Err("expected four or more complete seed pairs".into());
    }
    Ok(pairs
        .into_iter()
        .map(|(k, v)| (k, [(v[0][0] + v[1][0]) / 2., (v[0][1] + v[1][1]) / 2.]))
        .collect())
}
pub fn compare(args: &[String]) -> Result<Value> {
    let [a, b] = args else {
        return Err("provide two final-board directories".into());
    };
    let base = load(Path::new(a))?;
    let candidate = load(Path::new(b))?;
    if !base.keys().eq(candidate.keys()) {
        return Err("final board seeds differ".into());
    }
    let mut result = json!({"seedPairs":base.len()});
    for (i, key) in ["placementScore", "levelNineRate"].iter().enumerate() {
        let left = base.values().map(|a| a[i]).collect::<Vec<_>>();
        let right = candidate.values().map(|b| b[i]).collect::<Vec<_>>();
        let diff = left
            .iter()
            .zip(&right)
            .map(|(a, b)| b - a)
            .collect::<Vec<_>>();
        let boot = means(&diff, 45671, 12000);
        result[*key] = json!({"base":average(&left),"candidate":average(&right),"gain":average(&diff),"interval95":[boot[300],boot[11700]]});
    }
    Ok(result)
}
fn validate(v: &Value, seed: u64, count: usize) -> Result<()> {
    let games = rows(v)?;
    if games.len() != count || v["pairPoints"].as_array().map(Vec::len) != Some(count) {
        return Err("incorrect board capture count".into());
    }
    for (i, g) in games.iter().enumerate() {
        if g["seed"].as_u64() != Some(seed + 1_000_000 + (i / 2) as u64)
            || g["finalCaptureTiming"] != "pre-combat"
            || boards(g)?.len() != 8
        {
            return Err("wrong board timing, seed, or placement count".into());
        }
    }
    Ok(())
}
fn diagnostics(groups: &[Value]) -> Result<Value> {
    let mut teams: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for group in groups {
        for game in rows(group)? {
            for b in boards(game)? {
                teams
                    .entry(b["policy"].as_str().ok_or("missing board policy")?)
                    .or_default()
                    .push(b);
            }
        }
    }
    let mut view = json!({});
    for (team, boards) in teams {
        let mut stages = boards
            .iter()
            .map(|b| scalar(&b["stage"]))
            .collect::<Result<Vec<_>>>()?;
        stages.sort_by(f64::total_cmp);
        let sum = |k: &str| boards.iter().map(|b| scalar(&b[k])).sum::<Result<f64>>();
        let n = boards.len() as f64;
        let unused = boards
            .iter()
            .map(|b| {
                b["side"]["items"]
                    .as_array()
                    .map(Vec::len)
                    .ok_or("invalid board items")
            })
            .sum::<std::result::Result<usize, _>>()?;
        view[team] = json!({"boards":boards.len(),"medianLastPreparedStage":(stages[(stages.len()-1)/2]+stages[stages.len()/2])/2.,"topFourRate":boards.iter().filter(|b|b["place"].as_u64().unwrap_or(9)<=4).count() as f64/n,"meanEmptySlots":sum("emptySlots")?/n,"meanFillableSlots":sum("fillableSlots")?/n,"boardsWithFillableSlots":boards.iter().filter(|b|b["fillableSlots"].as_u64().unwrap_or(0)>0).count(),"meanUnusedItems":unused as f64/n});
    }
    Ok(view)
}
fn shard(
    cfg: &Config,
    stage: &Staging,
    machine: &str,
    workspace: &str,
    seed: u64,
) -> Result<Value> {
    let name = stage.0.file_name().unwrap().to_str().unwrap();
    let (code, _, error) = cfg.call(
        &[
            "push".into(),
            "--no-update".into(),
            "--to".into(),
            format!("/home/user/{workspace}/{name}"),
            machine.into(),
            stage.0.display().to_string(),
        ],
        45,
    )?;
    if code != 0 {
        return Err(error);
    }
    let script = r#"set -eu
cd "$1"
sha256sum -c weights.sha256 >&2
./pac-worker --rl-full-actions --rl-eval-best-within-kind --rl-eval=checkpoint.json --opponent=control.json "--output=out-$2" --workers=4 "--seed=$2" --validation-games=4 --capture-finals >&2
gzip -c "out-$2/validation.json" | base64"#;
    let (code, out, error) = cfg.call(
        &[
            "exec".into(),
            "--no-update".into(),
            "--stream".into(),
            "--timeout".into(),
            "140".into(),
            "--cwd".into(),
            workspace.into(),
            machine.into(),
            "--".into(),
            "sh".into(),
            "-c".into(),
            script.into(),
            "capture".into(),
            name.into(),
            seed.to_string(),
        ],
        160,
    )?;
    if code != 0 {
        return Err(error);
    }
    let mut encoded = String::new();
    let mut success = false;
    for line in out.lines() {
        if let Ok(frame) = serde_json::from_str::<Value>(line) {
            match frame["type"].as_str() {
                Some("stdout") => {
                    encoded.push_str(frame["data"].as_str().ok_or("invalid capture payload")?)
                }
                Some("exit") => success = frame["success"] == true,
                _ => {}
            }
        }
    }
    if !success {
        return Err("incomplete remote capture".into());
    }
    let bytes = STANDARD
        .decode(encoded.split_whitespace().collect::<String>())
        .map_err(|e| e.to_string())?;
    let artifact: Value =
        serde_json::from_reader(GzDecoder::new(bytes.as_slice())).map_err(|e| e.to_string())?;
    let trial = &artifact["validation"][0];
    if trial["contender"]["bestWithinKind"] != true {
        return Err("incorrect target selection".into());
    }
    validate(trial, seed, 4)?;
    Ok(json!({"results":trial["results"],"pairPoints":trial["pairPoints"]}))
}
pub fn capture(cfg: &Config, args: &[String]) -> Result<Value> {
    let mut pos = vec![];
    let mut wave = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--wave" {
            wave = it.next().and_then(|v| v.parse::<u64>().ok())
        } else if let Some(v) = a.strip_prefix("--wave=") {
            wave = v.parse().ok()
        } else {
            pos.push(PathBuf::from(a));
        }
    }
    let [checkpoint, pool_path, out] = pos.as_slice() else {
        return Err("provide checkpoint, retained pool and output".into());
    };
    let wave = wave.ok_or("missing --wave")?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("capture.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "another capture is active")?;
    let plan = json!({"label":format!("Wave {wave} · ranked targets"),"trainingWave":wave,"fullActions":true,"bestWithinKind":true,"checkpointSha256":digest(checkpoint)?,"actionInterfaceSha256":digest(&cfg.root.join("full-match/room.ts"))?,"control":"Craft","captureTiming":"pre-combat","nativeGames":32,"plannedShards":2,"gamesPerShard":16});
    let dest = out.join("plan.json");
    if dest.exists() && read(&dest)? != plan {
        return Err("capture already belongs to different inputs".into());
    }
    save(&dest, &plan)?;
    let pool = read(pool_path)?;
    let workspace = pool["directory"].as_str().ok_or("invalid pool directory")?;
    let mut machines = vec![];
    for v in pool["workers"]
        .as_object()
        .ok_or("invalid retained pool")?
        .values()
    {
        let m = v.as_str().ok_or("invalid worker")?;
        if !machines.contains(&m) {
            machines.push(m);
        }
    }
    let paths = GROUPS.map(|seed| out.join(format!("validation-{seed}.json")));
    let stage = if paths.iter().all(|path| path.is_file()) {
        None
    } else {
        if machines.len() < 8 {
            return Err("capture requires eight retained workers".into());
        }
        let control = cfg.root.join("full-match/benchmark/practice-policy.json");
        Some(Staging::with_files(vec![
            (checkpoint, "checkpoint.json".into()),
            (&control, "control.json".into()),
            (&cfg.worker, "pac-worker".into()),
        ])?)
    };
    let groups = std::thread::scope(|scope| {
        let tasks = GROUPS
            .into_iter()
            .enumerate()
            .map(|(group_index, seed)| {
                let path = &paths[group_index];
                let machines = &machines;
                let stage = stage.as_ref();
                scope.spawn(move || {
                    if path.is_file() {
                        let cached = read(path)?;
                        validate(&cached["validation"][0], seed, 16)?;
                        return Ok(cached["validation"][0].clone());
                    }
                    let stage = stage.ok_or("missing staged worker")?;
                    let chunks = std::thread::scope(|scope| {
                        let mut jobs = vec![];
                        for i in 0..4 {
                            let idx = group_index * 4 + i;
                            let first = machines[idx];
                            let next = machines[(idx + 8) % machines.len()];
                            let seed = seed + (2 * i) as u64;
                            jobs.push(scope.spawn(move || {
                                shard(cfg, stage, first, workspace, seed).or_else(|first_err| {
                                    shard(cfg, stage, next, workspace, seed)
                                        .map_err(|e| format!("{first_err}; retry: {e}"))
                                })
                            }));
                        }
                        jobs.into_iter()
                            .map(|h| h.join().map_err(|_| "capture worker panicked")?)
                            .collect::<Result<Vec<_>>>()
                    })?;
                    let mut games = vec![];
                    let mut points = vec![];
                    for c in chunks {
                        games.extend_from_slice(rows(&c)?);
                        points.extend_from_slice(c["pairPoints"].as_array().unwrap());
                    }
                    let trial = json!({"results":games,"pairPoints":points});
                    save(path, &json!({"validation":[&trial]}))?;
                    Ok(trial)
                })
            })
            .collect::<Vec<_>>();
        tasks
            .into_iter()
            .map(|t| t.join().map_err(|_| "board capture panicked")?)
            .collect::<Result<Vec<_>>>()
    })?;
    let view = diagnostics(&groups)?;
    save(&out.join("finish-diagnostics.json"), &view)?;
    Ok(view)
}
