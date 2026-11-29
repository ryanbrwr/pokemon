use crate::{
    experiment::{home, interval, local, put, read, record, run_game, worker},
    history,
    research_loop::{parallel, track_fit},
    tracker::Run,
};
use flate2::read::GzDecoder;
use pac_fleet::{
    boat::Config,
    process::{Result, digest},
    remote::Cloud,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};
fn entries(path: &Path) -> Result<Vec<PathBuf>> {
    if !path.exists() {
        return Ok(vec![]);
    }
    let mut p = fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .map(|e| e.map(|v| v.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>>>()?;
    p.sort();
    Ok(p)
}
fn load(file: &Path) -> Result<Value> {
    if file.exists() {
        read(file)
    } else {
        Ok(json!({}))
    }
}
fn shards(folder: &Path) -> Result<Vec<Value>> {
    let mut out = vec![];
    for dir in entries(folder)? {
        let file = dir.join("validation.json");
        if file.is_file() {
            let data = read(&file)?;
            out.extend_from_slice(
                data["validation"][0]["results"]
                    .as_array()
                    .ok_or("invalid validation shard")?,
            );
        }
    }
    Ok(out)
}
fn rows_table(run: &mut Run, name: &str, rows: &[Value]) -> Result<()> {
    let cols = rows[0]
        .as_object()
        .ok_or("invalid tabular row")?
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    run.table(
        name,
        &cols,
        rows.iter()
            .map(|row| json!(cols.iter().map(|k| row[*k].clone()).collect::<Vec<_>>()))
            .collect(),
    )
}
fn archive_arm(
    cfg: &Config,
    name: &str,
    title: &str,
    arm: &str,
    raw: Vec<Value>,
    config: &Value,
    extra: &Value,
    tags: &[&str],
) -> Result<()> {
    if raw.is_empty() {
        return Ok(());
    }
    let mut meta = config.clone();
    meta["experiment"] = name.into();
    meta["arm"] = arm.into();
    meta["title"] = title.into();
    let mut run = Run::start(
        &cfg.root,
        &format!("{name}/{arm}"),
        "evaluation",
        name,
        meta,
        tags,
    )?;
    let games = raw
        .into_iter()
        .map(|g| {
            if g.get("preFightBoards").is_some() || g.get("opponentRounds").is_some() {
                history::compact(&g)
            } else {
                Ok(g)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    let (score, mut summary) = record(&cfg.root, name, arm, &games, &mut run)?;
    if let Some(fields) = extra.as_object() {
        summary.as_object_mut().unwrap().extend(fields.clone());
    }
    run.finish(summary)?;
    println!(
        "{}",
        json!({"experiment":name,"arm":arm,"games":games.len(),"score":score["mean"]})
    );
    Ok(())
}
fn waves(cfg: &Config) -> Result<()> {
    let root = std::env::var_os("PAC_FLEET_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.root.join(".full-build/distributed-rl"));
    let mut rows = vec![];
    for p in entries(&root)? {
        let Some(w) = p
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("wave-"))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        let Ok(v) = read(&p.join("craft.json")) else {
            continue;
        };
        rows.push(json!({"wave":w,"craft_score":v["score"],"low":v["interval95"][0],"high":v["interval95"][1],"games":v["games"],"lobby_wins":v["challengerPlacements"][0]}));
    }
    if rows.is_empty() {
        return Ok(());
    }
    rows.sort_by_key(|r| r["wave"].as_u64());
    history::write_rows(&cfg.root, "waves", "craft-fixture", &rows)?;
    let mut run = Run::start(
        &cfg.root,
        "policy-gradient-waves",
        "history",
        "history",
        json!({"fixtureFirstSeed":94431001,"opponent":"Craft","note":"Scores on a fixture reused for selection across 180 checkpoints. Fresh-seed scores are lower."}),
        &["backfill"],
    )?;
    for mut r in rows {
        r.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        run.history_at(r["wave"].as_u64().unwrap(), r)?;
    }
    run.finish(json!({}))
}
fn paired(cfg: &Config, study: &Path) -> Result<()> {
    let mut games = 0;
    let mut rows = vec![];
    let mut roots = BTreeSet::new();
    let mut changes = BTreeMap::<String, Vec<f64>>::new();
    for f in entries(study)?
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "json"))
    {
        let v = read(&f)?;
        games += v["games"].as_u64().ok_or("missing paired games")?;
        for root in v["roots"].as_array().ok_or("missing paired roots")? {
            let ranks = &root["ranks"];
            let Some(base) = ranks["craft"].as_array() else {
                continue;
            };
            if base.is_empty() || base.iter().any(|n| !n.is_number()) {
                continue;
            }
            let mean =
                |a: &[Value]| a.iter().map(|v| v.as_f64().unwrap()).sum::<f64>() / a.len() as f64;
            let baseline = mean(base);
            for (k, a) in ranks.as_object().unwrap() {
                let Some(a) = a.as_array() else { continue };
                if k == "craft" || a.len() != base.len() || a.iter().any(|n| !n.is_number()) {
                    continue;
                }
                let score = mean(a);
                changes.entry(k.clone()).or_default().push(score - baseline);
                roots.insert((root["seed"].to_string(), root["seat"].to_string()));
                rows.push(json!({"seed":root["seed"],"seat":root["seat"],"stage":root["stage"],"intent":k,"futures":a.len(),"place":score,"craft_place":baseline,"place_change":score-baseline}));
            }
        }
    }
    if rows.is_empty() {
        return Ok(());
    }
    history::write_rows(&cfg.root, "decisions", "paired-rollouts", &rows)?;
    let mut run = Run::start(
        &cfg.root,
        "paired-spending-rollouts",
        "search",
        "diagnosis",
        json!({"roots":roots.len(),"games":games}),
        &["backfill"],
    )?;
    let mut summary = json!({});
    let mut table = vec![];
    for (k, vals) in changes {
        let ci = interval(&vals, 5000, 0.95);
        summary[format!("{k}/place_change")] = ci["mean"].clone();
        table.push(json!([
            k,
            vals.len(),
            ci["mean"],
            ci["low"],
            ci["high"],
            vals.iter().filter(|v| **v < 0.).count() as f64 / vals.len() as f64
        ]));
    }
    run.table(
        "by_intent",
        &[
            "intent",
            "roots",
            "placeChange",
            "low",
            "high",
            "rootsFavoringIntent",
        ],
        table,
    )?;
    rows_table(&mut run, "roots", &rows)?;
    run.finish(summary)
}
fn speed(cfg: &Config, root: &Path) -> Result<()> {
    let mut rows = vec![];
    for file in entries(root)?.into_iter().filter(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("speed"))
            && p.extension().is_some_and(|e| e == "log")
    }) {
        let name = file.file_stem().unwrap().to_string_lossy();
        let mut worker = 0;
        for line in fs::read_to_string(&file)
            .map_err(|e| e.to_string())?
            .lines()
        {
            if line.starts_with("== ") {
                worker += 1;
            }
            if let Some(values) = line.strip_prefix("RESULT ") {
                let p = values.split_whitespace().collect::<Vec<_>>();
                if p.len() != 4 {
                    return Err("invalid benchmark result".into());
                }
                let n = p[3].parse::<u64>().map_err(|e| e.to_string())?;
                let time = p[1].parse::<u64>().map_err(|e| e.to_string())? as f64 / 1000.;
                rows.push(json!({"benchmark":name,"worker":worker,"variant":p[0],"games":n,"seconds":time,"seconds_per_game":time/n as f64,"outcome_digest":p[2]}));
            }
        }
    }
    if rows.is_empty() {
        return Ok(());
    }
    history::write_rows(&cfg.root, "speed", "simulator-variants", &rows)?;
    let mut run = Run::start(
        &cfg.root,
        "simulator-speed",
        "benchmark",
        "infrastructure",
        json!({"unit":"one xlarge Boat worker, Craft lobbies"}),
        &["backfill"],
    )?;
    rows_table(&mut run, "variants", &rows)?;
    run.finish(json!({}))
}
pub fn backfill(cfg: &Config, args: &[String]) -> Result<()> {
    let arms_only = args == ["--arms-only"];
    if !args.is_empty() && !arms_only {
        return Err("backfill accepts --arms-only".into());
    }
    if !arms_only {
        waves(cfg)?;
    }
    let root = home(cfg);
    for (name, title, src, arms) in [
        (
            "decoder-ablation",
            "Wave 122 decoder ablation vs Craft",
            "preparation-ablation/development",
            vec!["A", "B", "C", "D"],
        ),
        (
            "control-swap",
            "Economy and roster swaps, Craft lineup in every arm",
            "preparation-control-swap/lineup",
            vec!["anchor-unmasked", "learner", "economy", "roster", "both"],
        ),
        (
            "leave-one-out",
            "Craft with one decision set handed to Wave 122",
            "preparation-control-swap/loo",
            vec![
                "anchor-unmasked",
                "anchor-loo-items",
                "anchor-loo-choices",
                "anchor-loo-rerolls",
                "anchor-loo-roster",
            ],
        ),
    ] {
        let dir = root.join(src);
        let report = load(&dir.join("report.json"))?;
        let mut meta = json!({"checkpoint":"wave-122"});
        if name == "decoder-ablation" {
            meta["arms"] =
                json!({"A":"original","B":"reposition filter","C":"formation pass","D":"both"});
        }
        for arm in arms {
            let row = if name == "control-swap" && arm == "anchor-unmasked" {
                &report["cappedCraft"]
            } else {
                &report["arms"][arm]
            };
            archive_arm(
                cfg,
                name,
                title,
                arm,
                shards(&dir.join(arm))?,
                &meta,
                &json!({"earlyWinRate":row["earlyWinRate"],"prepCutoffsPerGame":row["prepCutoffsPerGame"]}),
                &["backfill"],
            )?;
        }
    }
    for (folder, name) in [
        ("research", "oracles-512"),
        ("research-fast", "oracles-1536"),
    ] {
        for dir in entries(&root.join(folder).join("oracle"))?
            .into_iter()
            .filter(|d| d.is_dir())
        {
            let arm = dir.file_name().unwrap().to_string_lossy();
            let mut rows = vec![];
            for file in entries(&dir)?
                .into_iter()
                .filter(|f| f.extension().is_some_and(|e| e == "json"))
            {
                rows.extend(history::read_rows(&file)?);
            }
            archive_arm(
                cfg,
                name,
                "Craft with an unfair per-round advantage vs Craft",
                &arm,
                rows,
                &json!({"grant":"+2 per round, or combatLineup 2","pipeline":folder}),
                &json!({}),
                &["backfill", "headroom"],
            )?;
        }
    }
    for dir in entries(&root.join("value-search"))?
        .into_iter()
        .filter(|d| {
            d.is_dir()
                && d.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("evaluation-")
        })
    {
        let label = dir.file_name().unwrap().to_string_lossy();
        let name = format!("value-search-{}", &label[label.len().saturating_sub(10)..]);
        let report = load(&dir.join("report.json"))?;
        let mut rows = vec![];
        for f in entries(&dir)?.into_iter().filter(|f| {
            f.file_name().unwrap().to_string_lossy().starts_with('1')
                && f.extension().is_some_and(|e| e == "json")
        }) {
            rows.extend_from_slice(
                read(&f)?["results"]
                    .as_array()
                    .ok_or("invalid value search shard")?,
            );
        }
        archive_arm(
            cfg,
            &name,
            "Craft plus value model vs Craft",
            "craft+value",
            rows,
            &json!({"model":report["modelSha256"],"search":"one-step spending intent"}),
            &json!({"changedFraction":report["changedFraction"],"meanPredictedGain":report["meanPredictedGain"]}),
            &["backfill"],
        )?;
    }
    if !arms_only {
        for (name, path, features, games) in [
            (
                "value-v1",
                "value-search",
                "board, bench, shop, rivals",
                8192,
            ),
            (
                "value-v2-combat",
                "research",
                "v1 plus simulated combat strength",
                4096,
            ),
        ] {
            let d = root.join(path);
            if d.join("value-model-report.json").is_file() {
                let mut run = Run::start(
                    &cfg.root,
                    name,
                    "fit",
                    "value-model",
                    json!({"features":features,"games":games}),
                    &["backfill"],
                )?;
                let value = track_fit(cfg, name, &d, &mut run)?;
                run.finish(value)?;
            }
        }
        paired(cfg, &root.join("research/paired"))?;
        speed(cfg, &root)?;
    }
    Ok(())
}
pub fn golden(cfg: &Config, args: &[String]) -> Result<()> {
    let (mode, options) = args
        .split_first()
        .ok_or("golden requires check or record")?;
    if !matches!(mode.as_str(), "check" | "record") {
        return Err("golden requires check or record".into());
    }
    let opt = crate::experiment::options(options, &[], &["--boat"])?;
    let workers = opt
        .get("--boat")
        .map_or("14", |v| v[0])
        .parse::<usize>()
        .map_err(|e| e.to_string())?;
    if workers == 0 {
        return Err("positive worker count required".into());
    }
    let cases = [
        ("craft-plain", "none", "craft", 32, Some("craft")),
        ("craft-no-change-log", "1", "craft", 32, Some("craft")),
        ("craft-lean-fields", "2", "craft", 32, Some("craft")),
        ("oracle-gold", "2", "craft", 16, Some("oracle")),
        ("value-capture", "2", "craft", 16, None),
        ("learner-plain", "none", "learner", 16, Some("learner")),
        ("learner-lean-fields", "2", "learner", 16, Some("learner")),
        ("craft-warm", "warm", "craft", 32, Some("craft")),
        ("learner-warm", "warm", "learner", 16, Some("learner")),
        ("oracle-gold-warm", "warm", "craft", 16, Some("oracle")),
    ];
    let start = Instant::now();
    let output = home(cfg).join("golden/native");
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let craft = cfg.root.join("full-match/benchmark/practice-policy.json");
    let learner = cfg
        .root
        .join(".full-build/distributed-rl/checkpoint-122.json");
    let mut cloud = if local() {
        None
    } else {
        Some(Cloud::arena(cfg.clone(), &output, workers, 1)?)
    };
    let fingerprint = |b: &[u8]| format!("{:x}", Sha256::digest(b))[..16].to_owned();
    struct LocalDaemons(PathBuf);
    impl Drop for LocalDaemons {
        fn drop(&mut self) {
            let _ = pac_fleet::daemon::stop_all(&self.0);
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let daemons =
        LocalDaemons(std::env::temp_dir().join(format!("pacgold-{}", std::process::id())));
    let outcomes = Mutex::new(BTreeMap::new());
    for warm in [false, true] {
        if let Some(c) = &mut cloud {
            c.retained = warm;
        }
        let jobs = cases
            .iter()
            .enumerate()
            .filter(|(_, c)| (c.1 == "warm") == warm)
            .flat_map(|(i, _)| (0..2).map(move |r| (i, r)))
            .collect::<Vec<_>>();
        parallel(
            jobs.len(),
            crate::experiment::simultaneous_shards(workers),
            |j| {
                let (i, rep) = jobs[j];
                let (name, _, kind, n, _) = cases[i];
                let dir = output.join(format!("{name}-{rep}"));
                let mut args = vec![
                    format!("--opponent={}", craft.display()),
                    "--seed=1989000001".into(),
                    format!("--validation-games={n}"),
                    "--workers=16".into(),
                    format!("--output={}", dir.display()),
                ];
                if kind == "learner" {
                    args.extend([
                        "--rl-full-actions".into(),
                        format!("--rl-eval={}", learner.display()),
                        "--rl-eval-best-within-kind".into(),
                    ]);
                } else {
                    args.push(format!("--candidate={}", craft.display()));
                }
                if name.starts_with("oracle-gold") {
                    args.push("--oracle-gold=2".into());
                }
                if name == "value-capture" {
                    args.extend([
                        "--capture-value-states".into(),
                        "--explore-spending=0.3".into(),
                    ]);
                }
                let result = (|| {
                    let path = dir.join("validation.json");
                    if local() && warm {
                        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        pac_fleet::daemon::request(
                            &daemons.0,
                            crate::experiment::simultaneous_shards(workers),
                            worker(cfg).to_str().ok_or("worker path encoding")?,
                            &args,
                            true,
                        )?;
                    } else {
                        run_game(cfg, cloud.as_ref(), &args, &path, None)?;
                    }

                    let report = read(&path)?;
                    let games = report["validation"][0]["results"]
                        .as_array()
                        .ok_or("missing golden results")?
                        .iter()
                        .map(|g| fingerprint(json!([g["seed"], g["order"]]).to_string().as_bytes()))
                        .collect::<Vec<_>>();
                    if games.len() != n {
                        return Err("incomplete golden games".into());
                    }
                    let mut v = json!({"games":games});
                    if name == "value-capture" {
                        let archive = dir.join("value-states.jsonl.gz");
                        if cloud.is_some() {
                            run_game(cfg, cloud.as_ref(), &args, &archive, None)?;
                        }
                        let mut data = vec![];
                        GzDecoder::new(fs::File::open(archive).map_err(|e| e.to_string())?)
                            .read_to_end(&mut data)
                            .map_err(|e| e.to_string())?;
                        v["states"] = fingerprint(&data).into();
                    }
                    Ok::<_, String>(v)
                })();
                outcomes
                    .lock()
                    .unwrap()
                    .insert((i, rep), result.unwrap_or_else(|e| json!({"error":e})));
                Ok(())
            },
        )?;
    }
    drop(cloud);
    let outcomes = outcomes.into_inner().unwrap();
    let reference = std::env::var_os("PAC_GOLDEN_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.root.join("full-match/rl/golden.json"));
    let recorded = load(&reference)?;
    let mut rows = vec![];
    let mut failures = vec![];
    let mut next = json!({});
    let mut recordable = true;
    for (i, (name, level, kind, n, same)) in cases.iter().enumerate() {
        let left = &outcomes[&(i, 0)];
        let right = &outcomes[&(i, 1)];
        let finished = left.get("error").is_none() && right.get("error").is_none();
        let repeatable = finished && left == right;
        recordable &= repeatable;
        let twin = cases
            .iter()
            .enumerate()
            .find(|(j, c)| i != *j && same.is_some() && c.4 == *same);
        let consistent = twin.is_none_or(|(j, _)| {
            !finished
                || outcomes[&(j, 0)].get("error").is_some()
                || left["games"] == outcomes[&(j, 0)]["games"]
        });
        let matches = recorded["cases"]
            .get(*name)
            .filter(|_| finished)
            .map(|r| r == left);
        let ok = finished && repeatable && consistent && matches != Some(false);
        if !ok {
            failures.push(name.to_string());
        }
        rows.push(json!([
            name, kind, level, n, finished, repeatable, consistent, matches, ok
        ]));
        next[*name] = left.clone();
        println!(
            "{} {name} finished={finished} repeatable={repeatable} acrossLevels={consistent} matchesRecorded={matches:?}",
            if ok { "PASS" } else { "FAIL" }
        );
    }
    let hash = digest(&worker(cfg))?;
    let mut run = Run::start(
        &cfg.root,
        &format!("golden-{mode}"),
        "test",
        "tests",
        json!({"bundleSha256":hash,"seed":1990000001,"cases":cases.iter().map(|c|c.0).collect::<Vec<_>>()}),
        &[],
    )?;
    run.table(
        "cases",
        &[
            "case",
            "seat",
            "trackingLevel",
            "games",
            "finished",
            "sameOnTwoWorkers",
            "sameAcrossSpeedLevels",
            "matchesRecorded",
            "ok",
        ],
        rows,
    )?;
    run.finish(json!({"passed":failures.is_empty(),"failures":failures.len(),"seconds":start.elapsed().as_secs_f64()}))?;
    if mode == "record" {
        if !recordable {
            return Err("golden games are incomplete or replicas differed".into());
        }
        put(
            &reference,
            &json!({"seed":1990000001,"bundleSha256":hash,"cases":next}),
        )?;
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("golden games differ: {}", failures.join(", ")))
    }
}
