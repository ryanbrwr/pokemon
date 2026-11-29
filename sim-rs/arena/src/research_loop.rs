use crate::{
    experiment::{
        good_name, home, interval, local, options, put, read, run_game, supports, worker,
    },
    history,
    tracker::Run,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use pac_fleet::{
    boat::{Config, shard_games},
    process::{Result, digest, invoke, write_atomic},
    remote::Cloud,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};
fn entries(path: &Path) -> Result<Vec<PathBuf>> {
    let mut files = fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .map(|p| p.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>>>()?;
    files.sort();
    Ok(files)
}
fn mkdir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| e.to_string())
}
fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", from.display()))
}
fn outputs(mode: &str) -> Result<[&'static str; 2]> {
    match mode {
        "value" => Ok(["value-model.json", "value-model-report.json"]),
        "board" => Ok(["board-model.json", "board-model-report.json"]),
        _ => Err("unknown fit mode".into()),
    }
}
fn execute_fit(bin: &Path, dir: &Path, mode: &str, args: &[String]) -> Result<String> {
    let (code, out, err) = invoke(
        Command::new(bin)
            .current_dir(dir)
            .env("PAC_VALUE_DIR", dir)
            .arg(mode)
            .args(args),
        Duration::from_secs(3000),
    )?;
    if code != 0 {
        return Err(format!("fit exit {code}: {err}{out}"));
    }
    Ok(format!("{out}{err}"))
}
pub fn shard(args: &[String]) -> Result<()> {
    let (mode, settings) = args.split_first().ok_or("fit-shard requires a mode")?;
    let dir = std::env::current_dir().map_err(|e| e.to_string())?;
    let log = execute_fit(&dir.join("pac-fit"), &dir, mode, settings)?;
    eprint!("{log}");
    for filename in outputs(mode)? {
        let mut zip = GzEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(&fs::read(dir.join(filename)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        println!("PAC_FIT_BEGIN={filename}");
        let data = STANDARD.encode(zip.finish().map_err(|e| e.to_string())?);
        for chunk in data.as_bytes().chunks(3500) {
            println!("PAC_FIT_CHUNK={}", std::str::from_utf8(chunk).unwrap());
        }
        println!("PAC_FIT_END={}", data.len());
    }
    Ok(())
}
fn fit(cfg: &Config, mode: &str, inputs: &Path, dir: &Path, args: &[String]) -> Result<()> {
    mkdir(dir)?;
    let names = outputs(mode)?;
    // Boat's push skips git-ignored and hidden folders, so the upload is staged outside the repository.
    let stage = std::env::temp_dir().join(format!(
        "pac-fit-{}-{}",
        std::process::id(),
        dir.file_name().unwrap().to_string_lossy()
    ));
    let _ = fs::remove_dir_all(&stage);
    mkdir(&stage)?;
    if mode == "value" {
        let target = stage.join("corpus");
        mkdir(&target)?;
        for file in entries(inputs)? {
            if file.extension().is_some_and(|e| e == "gz") {
                copy(&file, &target.join(file.file_name().unwrap()))?;
            }
        }
    } else {
        for file in ["pokemons-data.csv", "context.jsonl.gz"] {
            copy(&inputs.join(file), &stage.join(file))?;
        }
    }
    let log = if local() {
        let bin = std::env::var_os("PAC_FIT")
            .map(PathBuf::from)
            .unwrap_or_else(|| cfg.root.join("sim-rs/research/target/release/pac-fit"));
        execute_fit(&bin, &stage, mode, args)?
    } else {
        let dist = cfg
            .worker
            .parent()
            .ok_or("Linux package has no directory")?;
        for f in ["pac-fit", "pac-arena"] {
            copy(&dist.join(f), &stage.join(f))?;
        }
        let (code, out, log) = invoke(
            Command::new(&cfg.cli)
                .current_dir(&cfg.root)
                .args([
                    "run",
                    "--personal",
                    "--no-env",
                    "--type",
                    "xlarge",
                    "--timeout",
                    "3000",
                    "--no-update",
                    "--push",
                ])
                .arg(&stage)
                .args(["--", "./pac-arena", "fit-shard", mode])
                .args(args),
            Duration::from_secs(3300),
        )?;
        if code != 0 {
            return Err(format!("Boat fit exit {code}: {log}"));
        }
        let mut current = None;
        let mut chunks = String::new();
        let mut done = vec![];
        for line in out.lines() {
            if let Some(file) = line.strip_prefix("PAC_FIT_BEGIN=") {
                if !names.contains(&file) || current.is_some() || done.contains(&file) {
                    return Err("invalid fit artifact header".into());
                }
                current = Some(file);
                chunks.clear();
            } else if let Some(chunk) = line.strip_prefix("PAC_FIT_CHUNK=") {
                chunks.push_str(chunk);
            } else if let Some(n) = line.strip_prefix("PAC_FIT_END=") {
                let f = current.take().ok_or("missing fit header")?;
                if n.parse::<usize>().ok() != Some(chunks.len()) {
                    return Err("incomplete fit transfer".into());
                }
                let packed = STANDARD.decode(&chunks).map_err(|e| e.to_string())?;
                let mut bytes = vec![];
                GzDecoder::new(&packed[..])
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string())?;
                write_atomic(&stage.join(f), &bytes)?;
                done.push(f);
            }
        }
        if done.len() != names.len() {
            return Err("incomplete fit artifacts".into());
        }
        log
    };
    for file in names {
        read(&stage.join(file))?;
        copy(&stage.join(file), &dir.join(file))?;
    }
    write_atomic(&dir.join("train.log"), log.as_bytes())?;
    fs::remove_dir_all(stage).map_err(|e| e.to_string())
}
pub fn fit_value(cfg: &Config, args: &[String]) -> Result<()> {
    let (path, flags) = args
        .split_first()
        .ok_or("fit-value requires corpus directory")?;
    let corpus = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
    fit(
        cfg,
        "value",
        &corpus,
        corpus.parent().ok_or("corpus parent missing")?,
        flags,
    )
}
pub(crate) fn parallel<F: Fn(usize) -> Result<()> + Sync>(
    n: usize,
    workers: usize,
    f: F,
) -> Result<()> {
    let next = AtomicUsize::new(0);
    thread::scope(|s| {
        let mut handles = vec![];
        for _ in 0..workers.min(n) {
            handles.push(s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    f(i)?;
                }
                Ok::<(), String>(())
            }));
        }
        for h in handles {
            h.join().map_err(|_| "research thread failed")??;
        }
        Ok(())
    })
}
pub fn run(cfg: &Config, args: &[String], probe: bool) -> Result<()> {
    let opt = options(
        args,
        &[],
        &[
            "--name",
            "--collect-games",
            "--eval-games",
            "--epochs",
            "--margin",
            "--boat",
        ],
    )?;
    let num = |k, d| {
        opt.get(k)
            .map_or(d, |v| v[0])
            .parse::<u64>()
            .map_err(|e| e.to_string())
    };
    let name = opt.get("--name").ok_or("--name required")?[0];
    let collect = num("--collect-games", "4096")?;
    let eval = num("--eval-games", "1024")?;
    let workers = num("--boat", "240")?;
    let epochs = num("--epochs", "8")?;
    let margin = opt
        .get("--margin")
        .map_or("0.05", |v| v[0])
        .parse::<f64>()
        .map_err(|e| e.to_string())?;
    if !good_name(name)
        || collect == 0
        || collect % 32 != 0
        || eval == 0
        || eval % 64 != 0
        || workers == 0
        || epochs == 0
    {
        return Err("invalid experiment name, epochs, worker count or game count".into());
    }
    let dir = home(cfg).join("loop").join(name);
    let corpus = dir.join("corpus");
    let model = dir.join("value-model.json");
    let craft = cfg.root.join("full-match/benchmark/practice-policy.json");
    let first = 1800000001 + u64::from(crc32fast::hash(name.as_bytes()) % 10000) * 10000;
    let argv = |seed: u64, n: u64, path: &Path, collection: bool| {
        let mut args = vec![
            format!("--candidate={}", craft.display()),
            format!("--opponent={}", craft.display()),
            format!("--seed={seed}"),
            format!("--validation-games={n}"),
            "--workers=16".into(),
            format!("--output={}", path.display()),
        ];
        if collection {
            args.extend([
                "--capture-value-states".into(),
                "--explore-spending=0.3".into(),
            ]);
        } else {
            args.push(format!("--spending-book={}", model.display()));
        }
        args
    };
    supports(cfg, &argv(first, 32, &dir, true))?;
    supports(cfg, &argv(1599000001, 64, &dir, false))?;
    if probe {
        return Ok(());
    }
    mkdir(&corpus)?;
    let size = shard_games(collect, workers, &[32, 16])?;
    let open = || {
        if local() {
            Ok(None)
        } else {
            Cloud::arena(cfg.clone(), &dir, workers as usize, 1).map(Some)
        }
    };
    let start = Instant::now();
    let run = Run::start(
        &cfg.root,
        &format!("{name}/collect"),
        "collect",
        name,
        json!({"games":collect,"firstSeed":first,"explore":0.3,"workers":workers,"bundleSha256":digest(&worker(cfg))?}),
        &[],
    )?;
    let cloud = open()?;
    parallel(
        (collect / size) as usize,
        crate::experiment::simultaneous_shards(workers as usize),
        |i| {
            let seed = first + 128 * i as u64;
            let target = corpus.join(format!("{seed}-{size}.jsonl.gz"));
            if target.is_file() {
                return Ok(());
            }
            let scratch = dir.join(".shards").join(seed.to_string());
            let tmp = scratch.join("value-states.jsonl.gz");
            run_game(
                cfg,
                cloud.as_ref(),
                &argv(seed, size, &scratch, true),
                &tmp,
                None,
            )?;
            fs::rename(tmp, target).map_err(|e| e.to_string())
        },
    )?;
    let ready = cloud.as_ref().map_or(workers as usize, |c| {
        c.fleet.info()["machines"].as_array().map_or(0, Vec::len)
    });
    drop(cloud);
    let seconds = start.elapsed().as_secs_f64();
    run.finish(json!({"seconds":seconds,"games_per_second":collect as f64/seconds.max(1.),"workers_ready":ready,"megabytes":entries(&corpus)?.iter().map(|p|p.metadata().map(|m|m.len()).unwrap_or(0)).sum::<u64>()as f64/1e6}))?;
    let mut run = Run::start(
        &cfg.root,
        &format!("{name}/fit"),
        "fit",
        name,
        json!({"epochs":epochs,"margin":margin,"shards":collect/size}),
        &[],
    )?;
    let start = Instant::now();
    fit(
        cfg,
        "value",
        &corpus,
        &dir,
        &[format!("--epochs={epochs}"), format!("--margin={margin}")],
    )?;
    let mut summary = track_fit(cfg, name, &dir, &mut run)?;
    summary["seconds"] = start.elapsed().as_secs_f64().into();
    run.model(
        &format!("value-model-{name}"),
        "value-model.json",
        &fs::read(&model).map_err(|e| e.to_string())?,
    )?;
    run.finish(summary)?;
    let size = shard_games(eval, workers, &[64, 32, 16])?;
    let mut run = Run::start(
        &cfg.root,
        &format!("{name}/evaluate"),
        "evaluation",
        name,
        json!({"games":eval,"firstSeed":1600000001,"opponent":"Craft","margin":margin,"modelSha256":digest(&model)?,"parity":0.5}),
        &[],
    )?;
    let start = Instant::now();
    let output = dir.join("evaluation");
    mkdir(&output)?;
    let cloud = open()?;
    parallel(
        (eval / size) as usize,
        crate::experiment::simultaneous_shards(workers as usize),
        |i| {
            let seed = 1600000001 + i as u64 * (size / 2);
            let target = output.join(format!("{seed}-{size}.json"));
            if target.is_file() {
                return Ok(());
            }
            let scratch = dir.join(".shards").join(seed.to_string());
            let tmp = scratch.join("validation.json");
            run_game(
                cfg,
                cloud.as_ref(),
                &argv(seed - 1000000, size, &scratch, false),
                &tmp,
                None,
            )?;
            let results = read(&tmp)?;
            let rows=results["validation"][0]["results"].as_array().ok_or("missing evaluation results")?.iter().map(|g|json!({"seed":g["seed"],"order":g["order"],"valueGain":g["valueGain"],"spendingChoices":g["spendingChoices"]})).collect::<Vec<_>>();
            put(&target, &json!(rows))
        },
    )?;
    drop(cloud);
    let mut games = vec![];
    for file in entries(&output)? {
        games.extend(history::read_rows(&file)?);
    }
    let places = history::record_games(&cfg.root, name, "craft+value", &games)?;
    let score = interval(
        &history::pairs(&games)?
            .values()
            .copied()
            .collect::<Vec<_>>(),
        5000,
        0.95,
    );
    let gains = |k: &str| {
        games
            .iter()
            .map(|g| g["valueGain"][k].as_u64().unwrap_or(0))
            .sum::<u64>()
    };
    run.bar(
        "placements",
        "Where the model's seats finished",
        &["place", "seats"],
        places
            .iter()
            .enumerate()
            .map(|(i, n)| json!([i + 1, n]))
            .collect(),
    )?;
    run.bar(
        "intents",
        "Spending choices taken",
        &["intent", "decisions"],
        ["craft", "bank", "level", "roll"]
            .into_iter()
            .map(|k| {
                json!([
                    k,
                    games
                        .iter()
                        .map(|g| g["spendingChoices"][k].as_u64().unwrap_or(0))
                        .sum::<u64>()
                ])
            })
            .collect(),
    )?;
    run.finish(json!({"score":score["mean"],"score_low":score["low"],"score_high":score["high"],"beats_craft":score["low"].as_f64().is_some_and(|v|v>0.5),"changed_fraction":gains("changed")as f64/gains("decisions").max(1)as f64,"games_per_second":eval as f64/start.elapsed().as_secs_f64().max(1.),"games":games.len()}))?;
    println!("{}", json!({"name":name,"score":score}));
    Ok(())
}
pub fn board(cfg: &Config, args: &[String]) -> Result<()> {
    let mut settings = vec![];
    let mut names = vec![];
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--only" {
            i += 1;
            while i < args.len() && !args[i].starts_with("--") {
                names.push(args[i].clone());
                i += 1;
            }
        } else {
            settings.push(args[i].clone());
            i += 1;
        }
    }
    let opt = options(
        &settings,
        &[],
        &["--experiment", "--minutes", "--epochs", "--output"],
    )?;
    let get = |k, d| opt.get(k).map_or(d, |v| v[0]);
    let name = get("--experiment", "context-effects-v6");
    let output = get("--output", name);
    if !good_name(output) || !good_name(name) {
        return Err("invalid board experiment name".into());
    }
    let choices = [
        ("attention-96x3", 96, 3, true, true),
        ("attention-64x2", 64, 2, true, true),
        ("attention-128x4", 128, 4, true, true),
        ("no-attention-96x3", 96, 3, false, true),
        ("no-attention-128x3", 128, 3, false, true),
        ("no-attention-96x3-without-swaps", 96, 3, false, false),
    ];
    if names.iter().any(|n| !choices.iter().any(|c| c.0 == n)) {
        return Err("unknown board model configuration".into());
    }
    let out = home(cfg).join("board-model").join(output);
    let stage = out.join(".boards");
    mkdir(&stage)?;
    let mut gz = GzEncoder::new(
        fs::File::create(stage.join("context.jsonl.gz")).map_err(|e| e.to_string())?,
        Compression::default(),
    );
    let mut count = 0;
    for arm in entries(&home(cfg).join("arena").join(name))?
        .into_iter()
        .filter(|p| p.is_dir() && !p.file_name().unwrap().to_string_lossy().starts_with('.'))
    {
        for file in entries(&arm)?
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
        {
            for game in history::read_rows(&file)? {
                for item in game["context"].as_array().into_iter().flatten() {
                    let mut row = item.clone();
                    row["seed"] = game["seed"].clone();
                    serde_json::to_writer(&mut gz, &row).map_err(|e| e.to_string())?;
                    gz.write_all(b"\n").map_err(|e| e.to_string())?;
                    count += 1;
                }
            }
        }
    }
    gz.finish().map_err(|e| e.to_string())?;
    if count == 0 {
        return Err("no board context observations in arena".into());
    }
    copy(
        &cfg.root
            .join(".full-upstream/app/models/precomputed/pokemons-data.csv"),
        &stage.join("pokemons-data.csv"),
    )?;
    let selected = choices
        .iter()
        .filter(|c| names.is_empty() || names.iter().any(|n| n == c.0))
        .collect::<Vec<_>>();
    parallel(selected.len(), selected.len(), |i| {
        let (n, w, l, attn, swaps) = *selected[i];
        let mut flags = vec![
            format!("--width={w}"),
            format!("--layers={l}"),
            format!("--epochs={}", get("--epochs", "30")),
            format!("--minutes={}", get("--minutes", "20")),
        ];
        if !attn {
            flags.push("--no-attention".into());
        }
        if !swaps {
            flags.push("--without-swaps".into());
        }
        let target = out.join(n);
        fit(cfg, "board", &stage, &target, &flags)?;
        println!(
            "{}",
            json!({"configuration":n,"report":read(&target.join("board-model-report.json"))?})
        );
        Ok(())
    })?;
    fs::remove_dir_all(stage).map_err(|e| e.to_string())
}
pub fn value_shards(cfg: &Config, args: &[String], capture: bool) -> Result<()> {
    let opt = options(
        args,
        &[],
        &[
            "--games",
            "--explore",
            "--boat",
            "--workers",
            "--decision-margin",
        ],
    )?;
    let num = |k, d| {
        opt.get(k)
            .map_or(d, |v| v[0])
            .parse::<usize>()
            .map_err(|e| e.to_string())
    };
    let games = num("--games", if capture { "8192" } else { "1024" })?;
    let machines = num("--boat", "30")?;
    let workers = num("--workers", "16")?;
    let explore = opt
        .get("--explore")
        .map_or("0.3", |v| v[0])
        .parse::<f64>()
        .map_err(|e| e.to_string())?;
    if games == 0
        || games % 16 != 0
        || !(1..=30).contains(&machines)
        || workers == 0
        || !(0.0..=1.0).contains(&explore)
    {
        return Err("expected whole 16-game shards, positive workers and valid exploration".into());
    }
    let root = home(cfg).join("value-search");
    let craft = cfg.root.join("full-match/benchmark/practice-policy.json");
    let mut model = root.join("value-model.json");
    if !capture && let Some(m) = opt.get("--decision-margin") {
        let margin = m[0].parse::<f64>().map_err(|e| e.to_string())?;
        if !margin.is_finite() {
            return Err("invalid decision margin".into());
        }
        let mut v = read(&model)?;
        v["margin"] = margin.into();
        model = root.join(format!("value-model-margin-{margin}.json"));
        put(&model, &v)?;
    }
    let first = if capture { 1500000001 } else { 1600000001 };
    let hash = digest(&worker(cfg))?;
    let dir = if capture {
        root.join("corpus")
    } else {
        root.join(format!("evaluation-{}", &digest(&model)?[..10]))
    };
    mkdir(&dir)?;
    if capture {
        let record = root.join("corpus-manifest.json");
        let mut manifest = json!({"firstSeed":first,"explore":explore,"bundleSha256":hash,"craftSha256":digest(&craft)?,"shardGames":16});
        if record.is_file() {
            let prev = read(&record)?;
            if prev != manifest {
                let legacy = root.join("self-play.cjs");
                if legacy.is_file() {
                    manifest["bundleSha256"] = digest(&legacy)?.into();
                }
                if prev != manifest {
                    return Err("registered value corpus inputs changed".into());
                }
            }
        } else {
            put(&record, &manifest)?;
        }
    }
    let cloud = if local() {
        None
    } else {
        Some(Cloud::arena(cfg.clone(), &dir, machines, 1)?)
    };
    let output = |seed| {
        dir.join(if capture {
            format!("{seed}.jsonl.gz")
        } else {
            format!("{seed}.json")
        })
    };
    parallel(
        games / 16,
        crate::experiment::simultaneous_shards(machines),
        |i| {
            let seed = first + i as u64 * if capture { 64 } else { 8 };
            let target = output(seed);
            if target.is_file() {
                return Ok(());
            }
            let scratch = root.join(".native-shards").join(seed.to_string());
            let argv_seed = if capture { seed } else { seed - 1000000 };
            let mut flags = vec![
                format!("--candidate={}", craft.display()),
                format!("--opponent={}", craft.display()),
                format!("--seed={argv_seed}"),
                "--validation-games=16".into(),
                format!("--workers={workers}"),
                format!("--output={}", scratch.display()),
            ];
            let tmp = if capture {
                flags.extend([
                    "--capture-value-states".into(),
                    format!("--explore-spending={explore}"),
                ]);
                scratch.join("value-states.jsonl.gz")
            } else {
                flags.push(format!("--spending-book={}", model.display()));
                scratch.join("validation.json")
            };
            run_game(cfg, cloud.as_ref(), &flags, &tmp, None)?;
            if capture {
                let mut text = String::new();
                GzDecoder::new(fs::File::open(&tmp).map_err(|e| e.to_string())?)
                    .read_to_string(&mut text)
                    .map_err(|e| e.to_string())?;
                let seeds = text
                    .lines()
                    .skip(1)
                    .map(|l| {
                        serde_json::from_str::<Value>(l)
                            .map_err(|e| e.to_string())
                            .and_then(|v| v["seed"].as_u64().ok_or("missing capture seed".into()))
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !seeds.into_iter().eq(seed + 1000000..seed + 1000016) {
                    return Err("unexpected value capture seeds".into());
                }
                fs::rename(tmp, target).map_err(|e| e.to_string())
            } else {
                let data = read(&tmp)?;
                let rows=data["validation"][0]["results"].as_array().ok_or("missing evaluation")?.iter().map(|r|json!({"seed":r["seed"],"order":r["order"],"valueGain":r["valueGain"],"spendingChoices":r["spendingChoices"]})).collect::<Vec<_>>();
                if rows.len() != 16
                    || rows
                        .iter()
                        .enumerate()
                        .any(|(i, r)| r["seed"] != seed + (i / 2) as u64)
                {
                    return Err("unexpected evaluation seeds".into());
                }
                put(&target, &json!({"results":rows}))
            }
        },
    )?;
    if !capture {
        let mut rows = vec![];
        for i in 0..games / 16 {
            let v = read(&output(first + i as u64 * 8))?;
            rows.extend_from_slice(v["results"].as_array().ok_or("invalid evaluation shard")?);
        }
        let scores = history::pairs(&rows)?.into_values().collect::<Vec<_>>();
        let (mean, lo, hi) = pac_fleet::bootstrap::interval(&scores, 246031, 10000, 250, 9749);
        let mut places = [0; 8];
        let mut intents = std::collections::BTreeMap::<String, u64>::new();
        let (mut n, mut changed, mut total_gain) = (0, 0, 0.);
        for g in &rows {
            for p in history::score(g)?.1 {
                places[p as usize - 1] += 1;
            }
            n += g["valueGain"]["decisions"].as_u64().unwrap_or(0);
            changed += g["valueGain"]["changed"].as_u64().unwrap_or(0);
            total_gain += g["valueGain"]["gain"].as_f64().unwrap_or(0.);
            for (k, v) in g["spendingChoices"].as_object().into_iter().flatten() {
                *intents.entry(k.clone()).or_default() += v.as_u64().unwrap_or(0);
            }
        }
        let report = json!({"modelSha256":digest(&model)?,"bundleSha256":hash,"games":games,"seedPairs":scores.len(),"firstSeed":first,"score":mean,"interval95":[lo,hi],"parity":0.5,"challengerPlacements":places,"decisions":n,"changedFraction":changed as f64/n.max(1)as f64,"meanPredictedGain":total_gain/changed.max(1)as f64,"intentChoices":intents});
        put(&dir.join("report.json"), &report)?;
        println!("{report}");
    } else {
        println!("{} captured shards", games / 16);
    }
    Ok(())
}

pub(crate) fn track_fit(cfg: &Config, name: &str, dir: &Path, run: &mut Run) -> Result<Value> {
    let report = read(&dir.join("value-model-report.json"))?;
    let mut epoch_rows = vec![];
    let fit_log = if dir.join("train.log").exists() {
        fs::read_to_string(dir.join("train.log")).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    for line in fit_log.lines() {
        let Some((prefix, data)) = line.split_once(" holdout ") else {
            continue;
        };
        let Some((model, epoch)) = prefix.split_once(" epoch ") else {
            continue;
        };
        if !matches!(model, "full" | "scalars") {
            continue;
        }
        let epoch = epoch
            .split('/')
            .next()
            .unwrap()
            .parse::<u64>()
            .map_err(|e| e.to_string())?;
        let metrics: Value = serde_json::from_str(data)
            .or_else(|_| serde_json::from_str(&data.replace(char::from(39), "\"")))
            .map_err(|e| e.to_string())?;
        let mut row = json!({"fit":name,"model":model,"epoch":epoch});
        row.as_object_mut()
            .unwrap()
            .extend(metrics.as_object().ok_or("invalid holdout report")?.clone());
        epoch_rows.push(row);
        run.history(json!({format!("{model}/holdout_cross_entropy"):metrics["crossEntropy"],format!("{model}/holdout_rmse"):metrics["rmse"],"epoch":epoch}))?;
    }
    history::write_rows(&cfg.root, "epochs", name, &epoch_rows)?;
    let mut gains = vec![];
    for (m, row) in report["greedyIntent"].as_object().into_iter().flatten() {
        gains.push(json!([
            m.parse::<f64>().map_err(|e| e.to_string())?,
            row["changedFraction"],
            row["meanPredictedGain"],
            row["estimatedPlacementChange"],
            row["interval95"][0],
            row["interval95"][1]
        ]));
    }
    run.table(
        "greedy_intent",
        &[
            "margin",
            "changedFraction",
            "meanPredictedGain",
            "estimatedPlacementChange",
            "low",
            "high",
        ],
        gains,
    )?;
    let mut summary = json!({"states/train":report["states"]["train"],"states/holdout":report["states"]["holdout"]});
    for scope in ["holdout", "holdoutEligible"] {
        for (model, metrics) in report[scope].as_object().into_iter().flatten() {
            summary[format!("{scope}/{model}/rmse")] = metrics["rmse"].clone();
        }
    }
    Ok(summary)
}
