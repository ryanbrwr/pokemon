//! Registered mirrored preparation studies and seed-disjoint entity imitation corpora.
use crate::{
    experiment::{options, read, supports, worker},
    history,
    research_loop::parallel,
};
use flate2::read::GzDecoder;
use pac_fleet::{
    boat::Config,
    bootstrap::{Random, sample},
    process::{Result, digest, invoke, write_atomic},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::Duration,
};
fn pretty(v: &Value) -> Vec<u8> {
    let mut v = v.clone();
    v.sort_all_objects();
    let mut bytes = serde_json::to_vec_pretty(&v).unwrap();
    bytes.push(b'\n');
    bytes
}
pub(crate) fn put(p: &Path, v: &Value) -> Result<()> {
    write_atomic(p, &pretty(v))
}
pub(crate) fn lock(p: &Path) -> Result<fs::File> {
    fs::create_dir_all(p).map_err(|e| e.to_string())?;
    let f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p.join("run.lock"))
        .map_err(|e| e.to_string())?;
    f.try_lock().map_err(|_| "study already running")?;
    Ok(f)
}
fn decoder(name: &str) -> Result<Option<&str>> {
    match name {
        "A" => Ok(None),
        "B" => Ok(Some("budget")),
        "C" => Ok(Some("formation")),
        "D" => Ok(Some("both")),
        _ => Err("decoder must be A, B, C or D".into()),
    }
}
pub(crate) fn craft(cfg: &Config) -> PathBuf {
    cfg.root.join("full-match/benchmark/practice-policy.json")
}
pub(crate) fn checkpoint(cfg: &Config) -> PathBuf {
    cfg.root
        .join(".full-build/distributed-rl/checkpoint-122.json")
}
pub(crate) fn pinned(cfg: &Config, folder: &Path) -> Result<PathBuf> {
    let target = folder.join("pac-worker");
    if !target.is_file() {
        let tmp = folder.join(format!(".pac-worker-{}", std::process::id()));
        fs::copy(worker(cfg), &tmp).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    }
    Ok(target)
}
pub(crate) fn signature(cfg: &Config, folder: &Path, legacy: &str) -> Result<String> {
    let old = folder.join(legacy);
    if old.is_file() {
        digest(&old)
    } else {
        digest(&pinned(cfg, folder)?)
    }
}
fn run(cfg: &Config, binary: &Path, args: &[String], p: &Path) -> Result<()> {
    fs::create_dir_all(p).map_err(|e| e.to_string())?;
    let (rc, out, err) = invoke(
        Command::new(binary).current_dir(&cfg.root).args(args),
        Duration::from_secs(1200),
    )?;
    write_atomic(&p.join("run.log"), format!("{out}{err}").as_bytes())?;
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("worker exited {rc}: {err}"))
    }
}
pub(crate) fn arguments(
    cfg: &Config,
    model: &Path,
    intervention: Option<&str>,
    seed: u64,
    pairs: u64,
    workers: usize,
    out: &Path,
) -> Vec<String> {
    let mut args = vec![
        "--rl-full-actions".into(),
        format!("--rl-eval={}", model.display()),
        format!("--opponent={}", craft(cfg).display()),
        "--rl-eval-best-within-kind".into(),
        format!("--seed={}", seed - 1000000),
        format!("--validation-games={}", pairs * 2),
        format!("--workers={workers}"),
        format!("--output={}", out.display()),
    ];
    if let Some(choice) = intervention {
        args.push(format!("--rl-eval-preparation-intervention={choice}"));
    }
    args
}
pub fn corpus(cfg: &Config, args: &[String], probe: bool) -> Result<()> {
    let (out, settings) = args.split_first().ok_or("expected corpus output")?;
    let out = std::path::absolute(out).map_err(|e| e.to_string())?;
    let opt = options(
        settings,
        &[],
        &[
            "--phase",
            "--checkpoint",
            "--decoder",
            "--parallel",
            "--max-new-shards",
            "--workers",
        ],
    )?;
    let get = |k, d| opt.get(k).map_or(d, |v| v[0]);
    let phase = get("--phase", "");
    let (first, total) = match phase {
        "teacher" => (1410101001_u64, 2000),
        "recovery-1" => (1510101001, 512),
        "recovery-2" => (1610101001, 512),
        "smoke" => (1710101001, 4),
        _ => return Err("unknown corpus phase".into()),
    };
    let recover = phase.starts_with("recovery");
    let stage = if phase == "smoke" { 4 } else { 26 };
    let prelude = if recover { 8 } else { 0 };
    let intervention = decoder(get("--decoder", "A"))?;
    let model = if let Some(files) = opt.get("--checkpoint") {
        Path::new(files[0])
            .canonicalize()
            .map_err(|e| e.to_string())?
    } else if recover {
        return Err("recovery requires a fitted checkpoint".into());
    } else {
        checkpoint(cfg)
    };
    let num = |k, d| get(k, d).parse::<usize>().map_err(|e| e.to_string());
    let lanes = num("--parallel", "4")?;
    let workers = num("--workers", "4")?;
    let max = opt
        .get("--max-new-shards")
        .map(|v| v[0].parse::<usize>().map_err(|e| e.to_string()))
        .transpose()?
        .unwrap_or(usize::MAX);
    if lanes == 0 || !(1..=24).contains(&workers) || max == 0 {
        return Err("invalid corpus worker/shard limit".into());
    }
    let width = if phase == "smoke" { 1 } else { 2 };
    let n = total / 2 / width;
    let held = sample(
        n,
        ((n as f64 * 0.2).round_ties_even() as usize).max(1),
        first as u32,
    )
    .into_iter()
    .collect::<HashSet<_>>();
    let plan = (0..n)
        .map(|i| {
            (
                first + (i * width) as u64,
                width as u64,
                if held.contains(&i) {
                    "holdout"
                } else {
                    "train"
                },
            )
        })
        .collect::<Vec<_>>();
    let argv = |seed, pairs, out: &Path| {
        let mut list = arguments(cfg, &model, intervention, seed, pairs, workers, out);
        list.extend([
            "--capture-craft-trajectory".into(),
            "--capture-craft-units".into(),
            format!("--capture-craft-trajectory-through-stage={stage}"),
            format!("--capture-craft-trajectory-prelude-actions={prelude}"),
            "--rl-eval-start-stage=60".into(),
        ]);
        list
    };
    supports(cfg, &argv(first, width as u64, &out))?;
    if probe {
        return Ok(());
    }
    let _lock = lock(&out)?;
    let binary = pinned(cfg, &out)?;
    let reg = json!({"phase":phase,"checkpointSha256":digest(&model)?,"craftSha256":digest(&craft(cfg))?,"bundleSha256":signature(cfg,&out,"self-play.cjs")?,"lastStage":stage,"learnerActionsPerPreparation":prelude,"intervention":intervention,"schedule":plan});
    let manifest = out.join("manifest.json");
    if manifest.is_file() && read(&manifest)? != reg {
        return Err("corpus manifest registered with different inputs".into());
    }
    put(&manifest, &reg)?;
    let mut remaining = max;
    let jobs = plan
        .iter()
        .copied()
        .filter(|(seed, _, split)| {
            let saved = out.join(split).join(format!("{seed}.jsonl.gz")).is_file()
                && out
                    .join(split)
                    .join(format!("{seed}.jsonl.receipt.json"))
                    .is_file();
            if saved {
                return true;
            }
            if remaining == 0 {
                return false;
            }
            remaining -= 1;
            true
        })
        .collect::<Vec<_>>();
    let totals = Mutex::new(BTreeMap::<&str, u64>::new());
    parallel(jobs.len(), lanes, |i| {
        let (seed, pairs, split) = jobs[i];
        let folder = out.join(split);
        let archive = folder.join(format!("{seed}.jsonl.gz"));
        let receipt = archive.with_extension("receipt.json");
        let seeds = (seed..seed + pairs).collect::<Vec<_>>();
        let directory = folder.join(format!("{seed}-native"));
        let report = directory.join("craft-units.jsonl.gz");
        if archive.is_file() && receipt.is_file() {
            let saved = read(&receipt)?;
            if saved["archiveSha256"] == digest(&archive)? && saved["seeds"] == json!(seeds) {
                *totals.lock().unwrap().entry(split).or_default() += saved["labeledMenus"]
                    .as_u64()
                    .ok_or("invalid corpus receipt")?;
                return Ok(());
            }
        }
        if !report.exists() {
            run(cfg, &binary, &argv(seed, pairs, &directory), &directory)?;
        }
        let file = fs::File::open(&report).map_err(|e| e.to_string())?;
        let mut lines = BufReader::new(GzDecoder::new(file)).lines();
        let header: Value = serde_json::from_str(
            &lines
                .next()
                .ok_or("empty corpus")?
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let games = header["results"]
            .as_array()
            .ok_or("missing corpus results")?;
        if header["intervention"] != json!(intervention)
            || games.len() != 2 * pairs as usize
            || games.iter().enumerate().any(|(i, g)| {
                g["seed"] != seed + i as u64 / 2
                    || recover
                        && g["craftTrajectoryPrelude"]
                            .as_object()
                            .is_none_or(|rows| rows.is_empty())
            })
        {
            return Err("unexpected captured schedule or decoder".into());
        }
        let mut count = vec![0_u64; games.len()];
        let mut labels = BTreeMap::<String, u64>::new();
        for line in lines {
            let v: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let d = &v["decision"];
            let options = d["options"].as_array().ok_or("missing menu")?;
            let c = d["chosen"].as_u64().ok_or("missing chosen action")? as usize;
            let g = v["game"].as_u64().ok_or("missing game")? as usize;
            if g >= count.len()
                || c >= options.len()
                || d["actions"].as_array().map(Vec::len) != Some(options.len())
                || ["board", "shop", "items", "choices"]
                    .iter()
                    .any(|k| d["unitContext"].get(k).is_none())
            {
                return Err("invalid native entity menu".into());
            }
            count[g] += 1;
            *labels
                .entry(
                    options[c]["kind"]
                        .as_str()
                        .ok_or("action missing kind")?
                        .into(),
                )
                .or_default() += 1;
        }
        if labels.is_empty() || games.iter().zip(&count).any(|(g, n)| g["labels"] != *n) {
            return Err("corpus labels are incomplete".into());
        }
        fs::rename(report, &archive).map_err(|e| e.to_string())?;
        let n = count.iter().sum::<u64>();
        put(
            &receipt,
            &json!({"seeds":seeds,"labeledMenus":n,"labelsByKind":labels,"archiveSha256":digest(&archive)?}),
        )?;
        *totals.lock().unwrap().entry(split).or_default() += n;
        Ok(())
    })?;
    put(
        &out.join(if jobs.len() == plan.len() {
            "report.json"
        } else {
            "progress.json"
        }),
        &json!({"games":2*jobs.iter().map(|j|j.1).sum::<u64>(),"labeledMenus":*totals.lock().unwrap(),"manifestSha256":digest(&manifest)?}),
    )
}
pub(crate) type Rounds = BTreeMap<u64, (u64, u64)>;
pub(crate) fn stats(games: &[Value]) -> Result<(Value, Rounds)> {
    let mut counts = BTreeMap::<u64, BTreeMap<String, u64>>::new();
    let mut early = Rounds::new();
    let mut actions = BTreeMap::<String, u64>::new();
    let (mut cut, mut prep, mut score, mut lobbies) = (0, 0, 0., 0);
    for g in games {
        let seed = g["seed"].as_u64().ok_or("missing seed")?;
        let pair = early.entry(seed).or_default();
        let (s, places) = history::score(g)?;
        if places.len() != 4 {
            return Err("invalid mirrored seats".into());
        }
        score += s;
        lobbies += usize::from(places.contains(&1));
        for row in g["opponentRounds"].as_array().ok_or("missing rounds")? {
            let stage = row["stage"].as_u64().ok_or("missing stage")?;
            let result = row["result"].as_str().ok_or("missing round result")?;
            *counts
                .entry(stage)
                .or_default()
                .entry(result.into())
                .or_default() += 1;
            if (4..=13).contains(&stage) {
                pair.0 += u64::from(result == "WIN");
                pair.1 += 1;
            }
        }
        for (k, row) in g["actionAudit"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| k.ends_with("/PICK"))
        {
            let _ = k;
            for (a, n) in row["actions"].as_object().into_iter().flatten() {
                *actions.entry(a.clone()).or_default() +=
                    n.as_u64().ok_or("invalid action count")?;
            }
        }
        cut += g["nativeRL"]["prepCutoffs"]
            .as_u64()
            .ok_or("missing preparation cutoffs")?;
        prep += g["nativeRL"]["prepActions"]
            .as_u64()
            .ok_or("missing preparation actions")?;
    }
    let (wins, total) = early.values().fold((0, 0), |(a, b), (c, d)| (a + c, b + d));
    if total == 0 {
        return Err("no direct early rounds".into());
    }
    let n = games.len() as f64;
    Ok((
        json!({"games":games.len(),"earlyWins":wins,"earlyRounds":total,"earlyWinRate":wins as f64/total as f64,"roundsByStage":counts,"prepActionsPerGame":prep as f64/n,"prepCutoffsPerGame":cut as f64/n,"pickXpPerGame":*actions.get("xp").unwrap_or(&0)as f64/n,"pickRepositionsPerGame":*actions.get("reposition").unwrap_or(&0)as f64/n,"pickActions":actions,"craftScore":score/n,"lobbyWins":lobbies}),
        early,
    ))
}
pub(crate) fn delta(left: &Rounds, right: &Rounds) -> Result<Value> {
    if left.keys().ne(right.keys()) {
        return Err("unmatched paired seeds".into());
    }
    let pairs = left.values().zip(right.values()).collect::<Vec<_>>();
    let mut rng = Random::new(246031);
    let effect = |x: (u64, u64, u64, u64)| x.0 as f64 / x.1 as f64 - x.2 as f64 / x.3 as f64;
    let sum = |x: (u64, u64, u64, u64), (l, r): (&(u64, u64), &(u64, u64))| {
        (x.0 + l.0, x.1 + l.1, x.2 + r.0, x.3 + r.1)
    };
    let diff = effect(pairs.iter().copied().fold((0, 0, 0, 0), sum));
    let mut draws = (0..10000)
        .map(|_| {
            let rows =
                (0..pairs.len()).map(|_| pairs[(rng.random() * pairs.len() as f64) as usize]);
            effect(rows.fold((0, 0, 0, 0), sum))
        })
        .collect::<Vec<_>>();
    draws.sort_by(f64::total_cmp);
    Ok(json!({"difference":diff,"interval95":[draws[250],draws[9749]]}))
}
fn prepare(cfg: &Config, folder: &Path) -> Result<Value> {
    let path = folder.join("manifest.json");
    if path.is_file() {
        return read(&path);
    }
    let mut source = fs::File::open("/dev/urandom").map_err(|e| e.to_string())?;
    let mut blocks = json!({});
    for (i, (k, n)) in [
        ("development", 256),
        ("selection", 512),
        ("confirmation", 512),
    ]
    .into_iter()
    .enumerate()
    {
        let mut b = [0; 4];
        let draw = loop {
            source.read_exact(&mut b).map_err(|e| e.to_string())?;
            let x = u32::from_le_bytes(b);
            if x < u32::MAX - u32::MAX % 90000000 {
                break x % 90000000;
            }
        };
        blocks[k] = json!({"games":n,"firstNativeSeed":1100000000+i as u32*100000000+draw});
    }
    let reserve = folder.join("reserved-seeds.json");
    put(
        &reserve,
        &json!({"selection":blocks["selection"],"confirmation":blocks["confirmation"]}),
    )?;
    let value = json!({"checkpointSha256":digest(&checkpoint(cfg))?,"craftSha256":digest(&craft(cfg))?,"bundleSha256":signature(cfg,folder,"self-play.cjs")?,"development":blocks["development"],"reservedSeedsSha256":digest(&reserve)?,"arms":{"A":null,"B":"budget","C":"formation","D":"both"},"primaryStages":[4,13],"earlyWinRateTarget":0.25,"estimator":"direct non-ghost PvP wins / all direct non-ghost PvP rounds","interval":"95% paired percentile bootstrap, resampling mirrored lobby seeds"});
    put(&path, &value)?;
    Ok(value)
}
pub fn ablate(cfg: &Config, args: &[String], probe: bool) -> Result<()> {
    let (folder, flags) = args.split_first().ok_or("expected output folder")?;
    let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
    let opt = options(
        flags,
        &["--smoke"],
        &[
            "--parallel",
            "--workers",
            "--block",
            "--candidate",
            "--fit-report",
            "--decoder",
            "--minimum-craft-gain",
        ],
    )?;
    let get = |k, d| opt.get(k).map_or(d, |v| v[0]);
    let block = get("--block", "development");
    let dev = block == "development";
    let smoke = opt.contains_key("--smoke");
    let lanes = get("--parallel", "4")
        .parse::<usize>()
        .map_err(|e| e.to_string())?;
    let workers = get("--workers", "4")
        .parse::<usize>()
        .map_err(|e| e.to_string())?;
    let minimum = get("--minimum-craft-gain", "0")
        .parse::<f64>()
        .map_err(|e| e.to_string())?;
    if lanes == 0
        || !(1..=24).contains(&workers)
        || !(0.0..=1.0).contains(&minimum)
        || !matches!(block, "development" | "selection" | "confirmation")
        || !dev
            && (smoke
                || !opt.contains_key("--candidate")
                || !opt.contains_key("--minimum-craft-gain"))
        || dev
            && ["--candidate", "--fit-report", "--minimum-craft-gain"]
                .iter()
                .any(|k| opt.contains_key(k))
        || dev && get("--decoder", "A") != "A"
    {
        return Err("invalid preparation ablation settings".into());
    }
    let main = checkpoint(cfg);
    let residual = cfg
        .root
        .join(".full-build/distributed-rl/checkpoint-option-residual-w82.json");
    let candidate = if dev {
        main.clone()
    } else {
        Path::new(get("--candidate", ""))
            .canonicalize()
            .map_err(|e| e.to_string())?
    };
    let intervention = decoder(get("--decoder", "A"))?;
    let arms = if dev {
        ["A", "B", "C", "D"]
            .into_iter()
            .map(|k| Ok((k, main.as_path(), decoder(k)?)))
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![
            ("candidate", candidate.as_path(), intervention),
            ("Wave122", main.as_path(), None),
            ("existingResidual", residual.as_path(), None),
        ]
    };
    let argv = |p: &Path, d, s, n, dir: &Path| {
        let mut a = arguments(
            cfg,
            p,
            d,
            s,
            n,
            if smoke { workers.min(2) } else { workers },
            dir,
        );
        a.extend([
            "--capture-action-audit".into(),
            "--capture-opponent-rounds".into(),
        ]);
        a
    };
    for (_, p, d) in &arms {
        supports(cfg, &argv(p, *d, 1000237381, 1, &folder))?;
    }
    if probe {
        return Ok(());
    }
    let _lock = lock(&folder)?;
    let binary = pinned(cfg, &folder)?;
    let manifest = prepare(cfg, &folder)?;
    if manifest["checkpointSha256"] != digest(&main)?
        || manifest["craftSha256"] != digest(&craft(cfg))?
        || manifest["bundleSha256"] != signature(cfg, &folder, "self-play.cjs")?
        || manifest["arms"] != json!({"A":null,"B":"budget","C":"formation","D":"both"})
    {
        return Err("registered ablation inputs changed".into());
    }
    let mut registration = Value::Null;
    let (dir, first, pairs) = if dev {
        (
            folder.join(if smoke { "smoke" } else { "development" }),
            if smoke {
                1000237381
            } else {
                manifest["development"]["firstNativeSeed"]
                    .as_u64()
                    .ok_or("missing seed")?
            },
            if smoke {
                1
            } else {
                manifest["development"]["games"]
                    .as_u64()
                    .ok_or("missing game count")?
                    / 2
            },
        )
    } else {
        let mut fit_hash = Value::Null;
        if read(&candidate)?.get("unitImitation").is_some() {
            let file = opt.get("--fit-report").map_or_else(
                || candidate.with_file_name("fit.json"),
                |v| PathBuf::from(v[0]),
            );
            let fit = read(&file)?;
            let train = fit["trainingSeeds"]
                .as_array()
                .ok_or("missing training seeds")?;
            let hold = fit["holdoutSeeds"]
                .as_array()
                .ok_or("missing holdout seeds")?;
            if fit["checkpointSha256"] != digest(&candidate)?
                || fit["intervention"] != json!(intervention)
                || fit["fullTeacherCorpus"] != true
                || fit["heldOutGatePassed"] != true
                || hold.iter().any(|s| train.contains(s))
            {
                return Err("unit imitation checkpoint has not passed held-out gate".into());
            }
            fit_hash = digest(&file)?.into();
        }
        registration = json!({"candidateSha256":digest(&candidate)?,"intervention":intervention,"fitReportSha256":fit_hash,"wave122Sha256":digest(&main)?,"existingResidualSha256":digest(&residual)?,"bundleSha256":signature(cfg,&folder,"candidate-self-play.cjs")?,"manifestSha256":digest(&folder.join("manifest.json"))?,"minimumEarlyWinRate":manifest["earlyWinRateTarget"],"minimumCraftGainOverWave122":minimum});
        let key = format!(
            "{:x}",
            Sha256::digest(pretty(
                &json!({"candidateSha256":registration["candidateSha256"],"intervention":intervention})
            ))
        );
        let selection = folder.join("selection").join(key);
        let dir = if block == "confirmation" {
            let selected = read(&selection.join("report.json"))?;
            if selected["registration"] != registration || selected["gatesPassed"] != true {
                return Err("same registered policy must pass selection".into());
            }
            folder.join("confirmation")
        } else {
            selection
        };
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let reg = dir.join("registration.json");
        if reg.is_file() && read(&reg)? != registration {
            return Err("candidate registration differs".into());
        }
        put(&reg, &registration)?;
        if dir.join("report.json").is_file() {
            return Ok(());
        }
        let reserved = folder.join("reserved-seeds.json");
        if digest(&reserved)? != manifest["reservedSeedsSha256"] {
            return Err("reserved seeds changed".into());
        }
        let sched = read(&reserved)?;
        (
            dir,
            sched[block]["firstNativeSeed"]
                .as_u64()
                .ok_or("missing reserved seed")?,
            sched[block]["games"]
                .as_u64()
                .ok_or("missing reserved count")?
                / 2,
        )
    };
    let jobs = (0..pairs)
        .step_by(8)
        .flat_map(|offset| {
            (0..arms.len()).map(move |a| (a, first + offset, (pairs - offset).min(8)))
        })
        .collect::<Vec<_>>();
    let rows = Mutex::new(BTreeMap::<(usize, u64), Vec<Value>>::new());
    parallel(jobs.len(), lanes, |i| {
        let (a, seed, n) = jobs[i];
        let (label, model, intervention) = arms[a];
        let out = dir.join(label).join(seed.to_string());
        let artifact = out.join("validation.json");
        if !artifact.is_file() {
            run(
                cfg,
                &binary,
                &argv(model, intervention, seed, n, &out),
                &out,
            )?;
        }
        let data = read(&artifact)?;
        let trial = &data["validation"][0];
        if trial["contender"]["preparationIntervention"] != json!(intervention)
            || trial["contender"]["bestWithinKind"] != true
        {
            return Err("unexpected decoder".into());
        }
        let games = trial["results"]
            .as_array()
            .ok_or("invalid ablation shard")?;
        if games.len() != 2 * n as usize
            || games
                .iter()
                .enumerate()
                .any(|(i, g)| g["seed"] != seed + i as u64 / 2)
        {
            return Err("invalid mirrored seeds".into());
        }
        rows.lock().unwrap().insert((a, seed), games.clone());
        Ok(())
    })?;
    let rows = rows.into_inner().unwrap();
    let mut stats_by_arm = json!({});
    let mut rounds = BTreeMap::new();
    for (i, (label, _, _)) in arms.iter().enumerate() {
        let games = rows
            .iter()
            .filter(|((arm, _), _)| *arm == i)
            .flat_map(|(_, g)| g.iter().cloned())
            .collect::<Vec<_>>();
        let (s, r) = stats(&games)?;
        stats_by_arm[*label] = s;
        rounds.insert(*label, r);
    }
    let contrasts = if dev {
        vec![
            ("budgetWithoutFormation", "B", "A"),
            ("formationWithoutBudget", "C", "A"),
            ("both", "D", "A"),
            ("budgetWithFormation", "D", "C"),
            ("formationWithBudget", "D", "B"),
        ]
    } else {
        vec![
            ("Wave122", "candidate", "Wave122"),
            ("existingResidual", "candidate", "existingResidual"),
        ]
    };
    let mut diff = json!({});
    for (k, l, r) in contrasts {
        diff[k] = delta(&rounds[l], &rounds[r])?;
    }
    let mut retries = vec![];
    for (a, seed, _) in jobs {
        let p = dir
            .join(arms[a].0)
            .join(seed.to_string())
            .join("simulator-retry.json");
        if p.is_file() {
            let mut v = read(&p)?;
            v["arm"] = arms[a].0.into();
            v["firstNativeSeed"] = seed.into();
            retries.push(v);
        }
    }
    let mut result =
        json!({"arms":stats_by_arm,"pairedEarlyWinRateDeltas":diff,"simulatorRetries":retries});
    if dev {
        result["manifestSha256"] = digest(&folder.join("manifest.json"))?.into();
    } else {
        for (k, p) in [
            ("candidateSha256", &candidate),
            ("wave122Sha256", &main),
            ("existingResidualSha256", &residual),
        ] {
            if registration[k] != digest(p)? {
                return Err("candidate inputs changed".into());
            }
        }
        let gain = stats_by_arm["candidate"]["craftScore"].as_f64().unwrap()
            - stats_by_arm["Wave122"]["craftScore"].as_f64().unwrap();
        result["gatesPassed"] = (gain >= minimum
            && diff["Wave122"]["interval95"][0].as_f64().unwrap() > 0.
            && stats_by_arm["candidate"]["earlyWinRate"].as_f64().unwrap()
                >= manifest["earlyWinRateTarget"].as_f64().unwrap())
        .into();
        result["craftGainOverWave122"] = gain.into();
        result["registration"] = registration;
    }
    put(&dir.join("report.json"), &result)
}
