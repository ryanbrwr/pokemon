//! Build an isolated native validation job and emit the Boat validation receipt protocol.
use crate::{boat::Config, process::Result};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
// JavaScript orders array-index keys first and uses its shortest decimal spelling.
fn wire(mut value: Value) -> Result<String> {
    use serde::Serialize;
    use std::io::Write;
    struct Numbers;
    impl serde_json::ser::Formatter for Numbers {
        fn write_f64<W: Write + ?Sized>(&mut self, w: &mut W, f: f64) -> std::io::Result<()> {
            w.write_all(ryu_js::Buffer::new().format(f).as_bytes())
        }
    }
    fn order(v: &mut Value) {
        match v {
            Value::Object(m) => {
                let mut entries = std::mem::take(m).into_iter().collect::<Vec<_>>();
                let index = |k: &str| {
                    k.parse::<u32>()
                        .ok()
                        .filter(|n| *n < u32::MAX && n.to_string() == k)
                        .unwrap_or(u32::MAX)
                };
                entries.sort_by_key(|(k, _)| index(k));
                for (key, mut child) in entries {
                    order(&mut child);
                    m.insert(key, child);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(order),
            _ => {}
        }
    }
    order(&mut value);
    let mut buf = vec![];
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut buf, Numbers,
        ))
        .map_err(|e| e.to_string())?;
    String::from_utf8(buf).map_err(|e| e.to_string())
}
fn read(path: &str) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{path}: {e}"))?)
        .map_err(|e| e.to_string())
}
fn write(path: &str, value: &Value) -> Result<()> {
    crate::process::write_atomic(Path::new(path), wire(value.clone())?.as_bytes())
}
fn env(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.into())
}
fn cp(src: &Path, dst: &Path) -> Result<()> {
    if let Some(d) = dst.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    fs::copy(src, dst)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", src.display()))
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub fn launch(cfg: &Config, args: &[String]) -> Result<()> {
    let (mode, values) = match args.first().map(String::as_str) {
        Some("--league" | "--rl-train" | "--finish" | "--final-rank" | "--live-finish") => {
            (&args[0][2..], &args[1..])
        }
        _ => ("validation", args),
    };
    let len = if matches!(mode, "league" | "rl-train") {
        5
    } else {
        3
    };
    if values.len() != len {
        return Err("validation needs POLICY SEED GAME_COUNT; league and rl-train need POLICY SEED GENERATIONS GAMES VALIDATION_GAMES".into());
    }
    let seed = values[1].parse::<u64>().map_err(|_| "invalid seed")?;
    let numbers = values[2..]
        .iter()
        .map(|s| s.parse::<u64>().map_err(|_| "invalid game count".into()))
        .collect::<Result<Vec<_>>>()?;
    let bundle = Temp(std::env::temp_dir().join(format!(
            "pac-boat-run-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    fs::create_dir_all(&bundle.0).map_err(|e| e.to_string())?;
    let stage = |src: &Path, name: &str| cp(src, &bundle.0.join(name));
    let dist = cfg.root.join("sim-rs/fleet/dist/linux-x64");
    stage(Path::new(&values[0]), "challenger.json")?;
    let opponent = env(
        "PAC_BOAT_OPPONENT",
        "full-match/benchmark/trained-policy.json",
    );
    stage(
        if mode == "rl-train" {
            Path::new(&values[0])
        } else {
            Path::new(&opponent)
        },
        "opponent.json",
    )?;
    if mode == "rl-train" {
        if let Some(path) = std::env::var_os("PAC_BOAT_RL_CHECKPOINT").filter(|p| !p.is_empty()) {
            stage(Path::new(&path), "rl-input.json")?
        }
        if env("PAC_BOAT_RL_FOUNDATION", "0") == "1" {
            stage(Path::new(&values[0]), "foundation.json")?
        }
    } else {
        for f in [
            "trained-policy.json",
            "elite-coach-lineups.json",
            "ranked-finish-lineups.json",
        ] {
            let name = format!("full-match/benchmark/{f}");
            stage(&cfg.root.join(&name), &name)?;
        }
        if matches!(mode, "finish" | "final-rank" | "live-finish") {
            let fresh = env(
                "PAC_BOAT_FRESH_FINALS",
                if mode == "live-finish" {
                    "full-match/benchmark/fresh-ranked-elite-finishes.json"
                } else {
                    ""
                },
            );
            if !fresh.is_empty() {
                stage(Path::new(&fresh), "fresh-finals.json")?
            }
        }
    }
    let job = json!({"mode":mode,"seed":seed,"numbers":numbers,"anchor":env("PAC_BOAT_ANCHOR_PRESSURE","0"),"frontier":env("PAC_BOAT_FRONTIER","0"),"rate":env("PAC_BOAT_RL_RATE","0.18"),"epochs":env("PAC_BOAT_RL_EPOCHS","1"),"budget":env("PAC_BOAT_RL_BUDGET_MS","0"),"only":env("PAC_BOAT_RL_TRAIN_ONLY","0")=="1","trace":env("PAC_BOAT_RL_TRACE","1"),"balance":env("PAC_BOAT_RL_BALANCE_PHASES","0")=="1"});
    fs::write(bundle.0.join("job.json"), serde_json::to_vec(&job).unwrap())
        .map_err(|e| e.to_string())?;
    let controller = std::env::var_os("PAC_FLEET_LINUX_CONTROLLER")
        .map(PathBuf::from).unwrap_or_else(|| dist.join("pac-fleet"));
    let mut entry = vec!["--", "./pac-fleet", "validation-worker", "job.json"];
    if mode == "rl-train" {
        let host = std::env::var_os("PAC_WORKER").map(PathBuf::from)
            .unwrap_or_else(|| cfg.root.join("sim-rs/target/release/pac-worker"));
        if host.is_file() {
            let host = host.canonicalize().map_err(|e| e.to_string())?;
            let support = Command::new(host).current_dir(&bundle.0).arg("--supports")
                .args(learner_arguments(&job, 16, &bundle.0)).output().map_err(|e| e.to_string())?;
            if !support.status.success() {
                return Err(format!("unsupported learner job: {}", String::from_utf8_lossy(&support.stderr)));
            }
        }
        crate::process::gzip_file(&cfg.worker, &bundle.0.join("pac-worker.gz"))?;
        crate::process::gzip_file(&controller, &bundle.0.join("pac-fleet.gz"))?;
        entry = vec!["--", "sh", "-ec",
            "gzip -d pac-worker.gz pac-fleet.gz && chmod +x pac-worker pac-fleet && exec ./pac-fleet validation-worker job.json"];
    } else {
        stage(&cfg.worker, "pac-worker")?;
        stage(&controller, "pac-fleet")?;
        if matches!(mode, "finish" | "live-finish" | "final-rank") {
            let trainer = std::env::var_os("PAC_FLEET_LINUX_TRAINER")
                .map(PathBuf::from).unwrap_or_else(|| dist.join("pac-train"));
            stage(&trainer, "pac-train")?;
        }
    }
    let timeout = env("PAC_BOAT_TIMEOUT_SECONDS", if mode == "rl-train" { "3600" } else { "900" });
    if timeout.parse::<u64>().ok().filter(|n| *n > 0).is_none() {
        return Err("PAC_BOAT_TIMEOUT_SECONDS must be a positive number of seconds".into());
    }
    let status = Command::new(&cfg.cli)
        .current_dir(&cfg.root)
        .args([
            "run",
            "--personal",
            "--no-env",
            "--type",
            &env("PAC_BOAT_SIZE", "large"),
            "--timeout",
            &timeout,
            "--no-update",
            "--push",
        ])
        .arg(&bundle.0)
        .args(entry)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("Boat validation exited {status}"))
    }
}
fn command(tool: &str, args: &[String]) -> Result<()> {
    let status = Command::new(tool)
        .args(args)
        .status()
        .map_err(|e| format!("{tool}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{tool} exited {status}"))
    }
}
fn summarize(v: &Value) -> Result<Value> {
    let games = v["results"].as_array().ok_or("missing validation games")?;
    let mut seeds = vec![];
    let mut pve = json!({});
    for g in games {
        if !seeds.contains(&g["seed"]) {
            seeds.push(g["seed"].clone())
        }
        for (stage, rows) in g["pveResults"].as_object().into_iter().flatten() {
            for row in rows.as_array().ok_or("invalid PvE results")? {
                let pol = row["policy"].as_str().ok_or("missing PvE policy")?;
                let a = &mut pve[stage][pol];
                if a.is_null() {
                    *a = json!({"attempts":0,"wins":0})
                }
                a["attempts"] = (a["attempts"].as_u64().unwrap() + 1).into();
                if row["outcome"] == "WIN" {
                    a["wins"] = (a["wins"].as_u64().unwrap() + 1).into();
                }
            }
        }
    }
    let mut r = json!({"score":v["pairScore"],"games":games.len(),"pairPoints":v["pairPoints"],"seeds":seeds,"summary":v["summary"],"candidate":{}});
    for k in ["id", "policy"] {
        if let Some(x) = v["contender"].get(k) {
            r["candidate"][k] = x.clone();
        }
    }
    if games.iter().any(|g| g["stages"].is_object()) {
        let mut stages = json!({});
        for stage in [16, 20, 24, 28] {
            let key = stage.to_string();
            let mut groups = indexmap::IndexMap::<&str, Vec<&Value>>::new();
            for g in games {
                for board in g["stages"][&key].as_array().into_iter().flatten() {
                    groups
                        .entry(board["policy"].as_str().ok_or("missing stage policy")?)
                        .or_default()
                        .push(board);
                }
            }
            let mut object = json!({});
            for (pol, rows) in groups {
                let mut row = json!({"survivingBoards":rows.len()});
                for k in [
                    "life",
                    "level",
                    "stars",
                    "completedItems",
                    "fieldComponents",
                    "traitItems",
                    "deepTraits",
                ] {
                    let vs = rows
                        .iter()
                        .map(|v| v[k].as_f64())
                        .collect::<Option<Vec<_>>>();
                    row[k] = vs
                        .map(|v| json!(v.iter().sum::<f64>() / v.len() as f64))
                        .unwrap_or(Value::Null);
                }
                object[pol] = row;
            }
            stages[key] = object;
        }
        r["stages"] = stages;
    }
    r["pve"] = pve;
    Ok(r)
}
fn live_manifest(trial: &Value) -> Result<()> {
    let summaries = trial["summary"]
        .as_array()
        .ok_or("missing policy summaries")?;
    let g = trial["results"].as_array().ok_or("missing captures")?;
    if summaries.len() != 2 || g.iter().any(|g| g["stageBoards"].is_null()) {
        return Err("missing mirrored stage boards".into());
    }
    fs::create_dir_all("captures").map_err(|e| e.to_string())?;
    let mut by_seed = Vec::<(u64, Vec<&Value>)>::new();
    for game in g {
        let seed = game["seed"].as_u64().ok_or("missing seed")?;
        if let Some((_, list)) = by_seed.iter_mut().find(|(s, _)| *s == seed) {
            list.push(game)
        } else {
            by_seed.push((seed, vec![game]));
        }
    }
    let mut policies = vec![];
    for s in summaries {
        let name = s["id"].as_str().ok_or("missing policy name")?;
        let mut files = vec![];
        for (seed, games) in &by_seed {
            let mut boards = vec![];
            for stage in [24, 28] {
                let key = stage.to_string();
                let sides = games
                    .iter()
                    .flat_map(|g| g["stageBoards"][&key].as_array().into_iter().flatten())
                    .filter(|r| r["policy"] == name)
                    .map(|r| &r["side"])
                    .collect::<Vec<_>>();
                boards.push(json!([stage, sides]));
            }
            let path = format!("captures/{name}-{seed}.json");
            write(
                &path,
                &json!({"seed":seed,"boards":boards,"codexStages":[]}),
            )?;
            files.push(path);
        }
        policies.push(json!({"name":name,"captures":files}));
    }
    write(
        "captures/manifest.json",
        &json!({"policies":policies,"bands":[{"name":"1450–1500 fresh","file":"fresh-finals.json","min":1450,"max":1500}],"stages":[24,28],"seedReplicates":2}),
    )
}
fn common_arguments(seed: u64, workers: usize) -> Vec<String> {
    vec![
        "--opponent=opponent.json".into(),
        format!("--seed={seed}"),
        format!("--workers={workers}"),
        "--output=.results".into(),
    ]
}
fn learner_arguments(job: &Value, workers: usize, dir: &Path) -> Vec<String> {
    let numbers = &job["numbers"];
    let mut argv = common_arguments(job["seed"].as_u64().unwrap_or_default(), workers);
    argv.extend([
        "--rl".into(),
        format!("--rl-rate={}", job["rate"].as_str().unwrap_or("")),
        format!("--rl-epochs={}", job["epochs"].as_str().unwrap_or("")),
        format!("--rl-trace={}", job["trace"].as_str().unwrap_or("")),
        format!("--rl-budget-ms={}", job["budget"].as_str().unwrap_or("")),
        format!("--generations={}", numbers[0]),
        format!("--games={}", numbers[1]),
        format!("--validation-games={}", numbers[2]),
    ]);
    if dir.join("rl-input.json").is_file() {
        argv.push("--rl-checkpoint=rl-input.json".into())
    }
    if dir.join("foundation.json").is_file() {
        argv.push("--rl-foundation=foundation.json".into())
    }
    if job["balance"] == true {
        argv.push("--rl-balance-phases".into())
    }
    if job["only"] == true {
        argv.push("--rl-only".into())
    }
    argv
}
pub fn worker(args: &[String]) -> Result<()> {
    let job = read(args.first().ok_or("missing job manifest")?)?;
    let mode = job["mode"].as_str().ok_or("missing mode")?;
    let seed = job["seed"].as_u64().ok_or("missing seed")?;
    let numbers = job["numbers"].as_array().ok_or("missing counts")?;
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(16);
    println!(
        "PAC_VM rust=pac-worker cpus={workers} os={}",
        std::env::consts::OS
    );
    let strv = |k: &str| job[k].as_str().unwrap_or("");
    let elite = "full-match/benchmark/elite-coach-lineups.json";
    let low = "full-match/benchmark/ranked-finish-lineups.json";
    if mode == "finish" {
        let captures = numbers[0]
            .as_u64()
            .filter(|n| (2..=8).contains(n))
            .ok_or("use 2–8 capture lobbies per policy")?;
        fs::create_dir_all("captures").map_err(|e| e.to_string())?;
        let mut policies = vec![];
        let mut jobs = vec![];
        for (name, file) in [
            ("checkpoint", "opponent.json"),
            ("challenger", "challenger.json"),
        ] {
            let mut files = vec![];
            for index in 0..captures {
                let seed = seed + index;
                let save = format!("captures/{name}-{seed}.json");
                jobs.push(vec![
                    "--calibration-capture".into(),
                    format!("--policy={file}"),
                    format!("--seed={seed}"),
                    format!("--collect-file={save}"),
                ]);
                files.push(save);
            }
            policies.push(json!({"name":name,"captures":files}));
        }
        for batch in jobs.chunks(workers) {
            std::thread::scope(|scope| {
                let handles = batch
                    .iter()
                    .map(|job| scope.spawn(|| command("./pac-worker", job)))
                    .collect::<Vec<_>>();
                for h in handles {
                    h.join().map_err(|_| "capture process thread failed")??;
                }
                Ok::<(), String>(())
            })?;
        }
        let mut bands = vec![
            json!({"name":"1150","file":low,"min":1100,"max":1195}),
            json!({"name":"1450–1495","file":elite,"min":1450,"max":1495}),
        ];
        if Path::new("fresh-finals.json").is_file() {
            bands.push(
                json!({"name":"1450–1500 fresh","file":"fresh-finals.json","min":1450,"max":1500}),
            )
        }
        write(
            "manifest.json",
            &json!({"policies":policies,"bands":bands,"stages":[24,28],"seedReplicates":3}),
        )?;
        command(
            "./pac-train",
            &[
                "--finish-sweep".into(),
                "manifest.json".into(),
                "anchor-results.json".into(),
                workers.to_string(),
            ],
        )?;
        println!("PAC_ANCHOR_RESULT={}", wire(read("anchor-results.json")?)?);
        return Ok(());
    }
    let mut argv = common_arguments(seed, workers);
    match mode {
        "rl-train" => argv = learner_arguments(&job, workers, Path::new(".")),
        "league" => {
            argv.extend([
                "--late".into(),
                "--parent=challenger.json".into(),
                format!("--generations={}", numbers[0]),
                format!("--games={}", numbers[1]),
                format!("--validation-games={}", numbers[2]),
                format!("--anchor-pressure={}", strv("anchor")),
            ]);
            if strv("frontier") != "0" {
                argv.push("--frontier".into())
            }
            if strv("frontier") == "refine" {
                argv.push("--refine".into())
            }
        }
        "validation" | "live-finish" | "final-rank" => {
            argv.extend([
                "--diagnostics".into(),
                "--candidate=challenger.json".into(),
                format!("--validation-games={}", numbers[0]),
            ]);
            if mode == "live-finish" {
                argv.push("--capture-stages".into())
            }
            if mode == "final-rank" {
                argv.push("--capture-finals".into())
            }
        }
        _ => return Err(format!("invalid validation mode {mode}")),
    }
    command("./pac-worker", &argv)?;
    if mode == "rl-train" {
        println!(
            "PAC_RL_CHECKPOINT={}",
            wire(read(".results/rl-checkpoint.json")?)?
        );
        if job["only"] == true {
            return Ok(());
        }
    }
    let validation = read(".results/validation.json")?;
    let trials = validation["validation"]
        .as_array()
        .ok_or("missing validation")?;
    if mode == "league" {
        let l = read(".results/league.json")?;
        let generations = l.as_array().ok_or("missing generations")?;
        let latest = generations.last().ok_or("empty league")?;
        let standings = latest["summary"]
            .as_array()
            .ok_or("missing standings")?
            .iter()
            .map(|v| {
                Value::Object(
                    ["id", "meanPlace", "fitness", "anchorFitness"]
                        .iter()
                        .filter_map(|k| v.get(*k).map(|x| ((*k).into(), x.clone())))
                        .collect(),
                )
            })
            .collect::<Vec<_>>();
        println!(
            "PAC_LEAGUE={}",
            wire(
                json!({"trainingGames":generations.iter().map(|g|g["results"].as_array().map_or(0,Vec::len)).sum::<usize>(),"anchorPressure":strv("anchor").parse::<f64>().map_err(|_|"invalid anchor pressure")?,"finalTrainingStandings":standings,"promoted":validation["promoted"],"validation":trials.iter().map(summarize).collect::<Result<Vec<_>>>()?})
            )?
        );
    } else {
        println!(
            "PAC_RESULT={}",
            wire(summarize(trials.first().ok_or("no validation trial")?)?)?
        );
    }
    if mode == "live-finish" {
        live_manifest(&trials[0])?;
        command(
            "./pac-train",
            &[
                "--finish-sweep".into(),
                "captures/manifest.json".into(),
                "anchor-results.json".into(),
                workers.to_string(),
            ],
        )?;
        println!("PAC_ANCHOR_RESULT={}", wire(read("anchor-results.json")?)?);
    }
    if mode == "final-rank" {
        let mut a = vec![
            "--final-rank-holdout".into(),
            ".results/validation.json".into(),
            "1100–1195".into(),
            low.into(),
            "1100".into(),
            "1195".into(),
            "1450–1495".into(),
            elite.into(),
            "1450".into(),
            "1495".into(),
        ];
        if Path::new("fresh-finals.json").is_file() {
            a.extend([
                "1450–1500 fresh".into(),
                "fresh-finals.json".into(),
                "1450".into(),
                "1500".into(),
            ])
        }
        command("./pac-train", &a)?;
    }
    Ok(())
}
