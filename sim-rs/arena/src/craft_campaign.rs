//! Switch and version sweeps, and one-time Craft promotion confirmations.
use crate::{
    experiment::{home, local, options, policy, read, simultaneous_shards, worker},
    preparation::{craft, lock, put},
    research_loop::parallel,
};
use pac_fleet::{
    boat::Config,
    bootstrap::means,
    process::{Result, digest, invoke},
    remote::Cloud,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};
const SWITCHES: &str = include_str!("sweep-switches.json");
const NOTE: &str =
    "Switch choice uses placement against the baseline and the 1400-1449 training lineups only.";
struct Arm {
    name: String,
    candidate: Value,
    opponent: PathBuf,
    anchor: Option<(PathBuf, &'static str)>,
    games: u64,
}
struct Campaign<'a> {
    cfg: &'a Config,
    folder: PathBuf,
    first: u64,
    per: u64,
    boats: usize,
    keep: bool,
    scoreboard: bool,
    confirmation: bool,
    replays: PathBuf,
    arms: Vec<Arm>,
}
fn array(a: &Value) -> Result<&Vec<Value>> {
    a.as_array().ok_or_else(|| "expected game rows".into())
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| "invalid campaign statistic".into())
}
fn scores(games: &[Value]) -> Result<Vec<f64>> {
    let mut groups = BTreeMap::<u64, Vec<f64>>::new();
    for g in games {
        let order = array(&g["order"])?;
        let points = order
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == "challenger")
            .map(|(i, _)| order[i + 1..].iter().filter(|s| **s == "incumbent").count())
            .sum::<usize>();
        groups
            .entry(g["seed"].as_u64().ok_or("missing seed")?)
            .or_default()
            .push(points as f64 / 16.);
    }
    Ok(groups
        .into_values()
        .map(|v| v.iter().sum::<f64>() / v.len() as f64)
        .collect())
}
fn placement(games: &[Value], confirm: bool) -> Result<Value> {
    let scores = scores(games)?;
    if scores.is_empty() {
        return Err("campaign has no seeds".into());
    }
    let boot = means(&scores, 246031, if confirm { 10000 } else { 4000 });
    let score = scores.iter().sum::<f64>() / scores.len() as f64;
    let (lo, hi) = if confirm {
        (boot[250], boot[9749])
    } else {
        (boot[100], boot[3899])
    };
    let mut v = json!({"games":games.len(),"score":score,"interval95":[lo,hi]});
    if confirm {
        v["seedPairs"] = json!(scores.len());
        v["passed"] = json!(lo > 0.5);
        v["milestone"] = json!(score >= 0.55);
        v["challengerPlacements"] = json!(
            (0..8)
                .map(|i| games
                    .iter()
                    .filter(|g| g["order"][i] == "challenger")
                    .count())
                .collect::<Vec<_>>()
        );
    }
    Ok(v)
}
fn ruler(games: &[Value], policy: &str) -> Result<Value> {
    let shares = [0., 1. / 3., 2. / 3., 1.];
    let mut out = json!({});
    for stage in [24, 28] {
        let rows = games
            .iter()
            .flat_map(|g| g["anchorBoards"].as_array().into_iter().flatten())
            .filter(|b| b["policy"] == policy && b["stage"] == stage)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            continue;
        }
        let mut frac = [0.; 4];
        for i in 0..4 {
            let (mut wins, mut fights) = (0., 0.);
            for r in &rows {
                wins += number(&r["graded"][i]["wins"])?;
                fights += number(&r["graded"][i]["fights"])?;
            }
            frac[i] = wins / fights.max(1.);
        }
        let mut level = if frac[0] < 0.5 { 0. } else { 1. };
        for i in 0..3 {
            if frac[i] >= 0.5 && frac[i + 1] < 0.5 {
                level = shares[i]
                    + (shares[i + 1] - shares[i]) * (frac[i] - 0.5) / (frac[i] - frac[i + 1]);
            }
        }
        let mut report = json!({"boards":rows.len(),"aliveShare":rows.len()as f64/(4*games.len())as f64,"winsByItemShare":frac,"breakEvenItemShare":level});
        for k in [
            "level",
            "deepTraits",
            "threeItemUnits",
            "completedItems",
            "ultra",
        ] {
            let mut sum = 0.;
            for r in &rows {
                sum += number(&r[k])?
            }
            report[k] = json!(sum / rows.len() as f64);
        }
        out[stage.to_string()] = report;
    }
    Ok(out)
}
fn shard_rows(folder: &Path) -> Result<Vec<Value>> {
    let mut files = Vec::new();
    for f in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let p = f.map_err(|e| e.to_string())?.path();
        if p.extension().is_some_and(|e| e == "json") {
            files.push(p)
        }
    }
    files.sort();
    let mut games = vec![];
    for f in files {
        let mut v = read(&f)?;
        games.append(v.as_array_mut().ok_or("invalid stored shard")?);
    }
    Ok(games)
}
fn sweep_report(
    folder: &Path,
    names: &[String],
    scoreboard: bool,
    incomplete: &BTreeSet<String>,
    seconds: u64,
) -> Result<Value> {
    let mut report = json!({"manifestSha256":digest(&folder.join("manifest.json"))?,"seconds":seconds,"incomplete":incomplete,"arms":{}});
    let mut all = vec![];
    for name in names {
        let games = shard_rows(&folder.join(name))?;
        if games.is_empty() {
            continue;
        }
        let mut row =
            json!({"placement":placement(&games,false)?,"ruler":ruler(&games,"challenger")?});
        if scoreboard {
            let mut tally = BTreeMap::<u64, [f64; 2]>::new();
            for g in &games {
                for s in array(&g["stageMatched"])? {
                    if s["policy"] == "challenger" {
                        let x = tally
                            .entry(s["stage"].as_u64().ok_or("invalid stage")?)
                            .or_default();
                        x[0] += number(&s["wins"])?;
                        x[1] += number(&s["fights"])?;
                    }
                }
            }
            row["winRateVsReplayBoards"] = json!(
                tally
                    .into_iter()
                    .map(|(k, [w, n])| (k, w / n.max(1.)))
                    .collect::<BTreeMap<_, _>>()
            );
        }
        if name.starts_with("milestone") {
            row["opponentRuler"] = ruler(&games, "incumbent")?
        } else {
            all.extend(games);
        }
        report["arms"][name] = row;
    }
    report["baselineRuler"] = ruler(&all, "incumbent")?;
    Ok(report)
}
fn plan_names(scoreboard: bool) -> Result<Vec<String>> {
    if scoreboard {
        Ok(["old-craft", "craft-v3", "craft-v4", "craft-v5"]
            .into_iter()
            .flat_map(|name| [format!("{name}-1400"), format!("{name}-1100")])
            .collect())
    } else {
        let mut names = serde_json::from_str::<serde_json::Map<String, Value>>(SWITCHES)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(k, _)| k)
            .collect::<Vec<_>>();
        names.extend(["milestone-1100-band".into(), "milestone-1400-band".into()]);
        Ok(names)
    }
}
fn project(raw: &Value, confirm: bool, scoreboard: bool) -> Result<Vec<Value>> {
    let mut result = vec![];
    for game in array(&raw["validation"][0]["results"])? {
        let mut row = json!({"seed":game["seed"],"order":game["order"]});
        if !confirm {
            let mut boards = vec![];
            for b in array(&game["anchorBoards"])? {
                if b["graded"].is_array() {
                    let mut v = json!({});
                    for k in [
                        "policy",
                        "stage",
                        "level",
                        "deepTraits",
                        "threeItemUnits",
                        "completedItems",
                        "graded",
                    ] {
                        v[k] = b[k].clone();
                    }
                    v["ultra"] = json!(b["profile"]["rarity"]["ULTRA"].as_f64().unwrap_or(0.));
                    boards.push(v);
                }
            }
            row["anchorBoards"] = json!(boards);
            if scoreboard {
                row["stageMatched"]=json!(array(&game["stageMatched"])?.iter().map(|v|json!({"policy":v["policy"],"stage":v["stage"],"wins":v["wins"],"fights":v["fights"]})).collect::<Vec<_>>());
            }
        }
        result.push(row);
    }
    Ok(result)
}
impl Campaign<'_> {
    fn execute(&self) -> Result<(Vec<Value>, BTreeSet<String>)> {
        let mut jobs = vec![];
        let work = self.folder.join(".native-shards");
        for (i, a) in self.arms.iter().enumerate() {
            let dest = self.folder.join(&a.name);
            fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            let candidate = work.join(&a.name).join("candidate.json");
            put(&candidate, &a.candidate)?;
            for n in (0..a.games / 2).step_by((self.per / 2) as usize) {
                let seed = self.first + n;
                let target = dest.join(format!("{seed}.json"));
                if !target.is_file() {
                    jobs.push((i, seed, target, candidate.clone()));
                }
            }
        }
        let cloud = if local() || jobs.is_empty() {
            None
        } else {
            Some(Cloud::research(
                self.cfg.clone(),
                &self.folder,
                self.boats,
                1,
                self.keep,
            )?)
        };
        let abandoned = Mutex::new(BTreeSet::new());
        parallel(jobs.len(), simultaneous_shards(self.boats), |index| {
            let (i, seed, target, policy) = &jobs[index];
            let a = &self.arms[*i];
            let scratch = work.join(&a.name).join(seed.to_string());
            let args = vec![
                format!("--candidate={}", policy.display()),
                format!("--opponent={}", a.opponent.display()),
                format!("--seed={}", seed - 1_000_000),
                format!("--validation-games={}", self.per),
                "--workers=16".into(),
                format!("--output={}", scratch.display()),
            ];
            let take = || -> Result<()> {
                let mut args = args;
                let mut env = vec![];
                if let Some((anchors, band)) = &a.anchor {
                    args.push("--anchor-graded".into());
                    env.push(("PAC_TRAINING_ANCHORS", anchors.display().to_string()));
                    env.push(("PAC_ANCHOR_BAND", band.to_string()));
                }
                if self.scoreboard {
                    args.push("--stage-matched".into());
                    env.push(("PAC_STAGE_LINEUPS", self.replays.display().to_string()));
                }
                let file = scratch.join("validation.json");
                fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
                if let Some(c) = &cloud {
                    for (name, v) in env {
                        let k = match name {
                            "PAC_TRAINING_ANCHORS" => "--fleet-training-anchors",
                            "PAC_ANCHOR_BAND" => "--fleet-anchor-band",
                            _ => "--fleet-stage-lineups",
                        };
                        args.push(format!("{k}={v}"));
                    }
                    c.run(&args, &file)?;
                } else {
                    let (rc, _, err) = invoke(
                        Command::new(worker(self.cfg))
                            .current_dir(&self.cfg.root)
                            .envs(env)
                            .args(args),
                        Duration::from_secs(1200),
                    )?;
                    if rc != 0 {
                        return Err(err);
                    }
                }
                let games = project(&read(&file)?, self.confirmation, self.scoreboard)?;
                if games.len() != self.per as usize
                    || games
                        .iter()
                        .enumerate()
                        .any(|(i, g)| g["seed"] != seed + (i / 2) as u64)
                {
                    return Err("shard returned different mirrored seed schedule".into());
                }
                put(target, &json!(games))?;
                fs::remove_dir_all(&scratch).map_err(|e| e.to_string())?;
                Ok(())
            };
            if let Err(e) = take() {
                if self.confirmation {
                    return Err(e);
                }
                abandoned.lock().unwrap().insert(a.name.clone());
                eprintln!("{} shard {seed} abandoned: {e}", a.name);
            }
            Ok(())
        })?;
        let rows = if self.confirmation {
            shard_rows(&self.folder.join(&self.arms[0].name))?
        } else {
            vec![]
        };
        Ok((rows, abandoned.into_inner().unwrap()))
    }
}

fn confirmation(
    cfg: &Config,
    home: &Path,
    version: &str,
) -> Result<(u64, u64, Value, Value, PathBuf)> {
    let old = craft(cfg);
    let opponent = if version == "v3" {
        old
    } else {
        policy(cfg, "baseline")?
    };
    let base = read(&opponent)?;
    let (first, games, mut candidate, label, previous, development) = match version {
        "v3" => {
            let v = read(&home.join("preparation-ablation/reserved-seeds.json"))?;
            let s = &v["selection"];
            (
                s["firstNativeSeed"]
                    .as_u64()
                    .ok_or("missing first selection seed")?,
                s["games"].as_u64().ok_or("missing selection games")?,
                read(&home.join("ladder/finalist-g0-29.json"))?,
                "Craft v2 with vertical plan",
                "",
                0.5637,
            )
        }
        "v4" => (
            3333000001,
            1024,
            base.clone(),
            "Craft v3 with the measured item table and carousel preference 3",
            "Craft v3",
            0.5633,
        ),
        "v5" => (
            3666000001,
            1024,
            base.clone(),
            "Craft v4 with measured unit values at weight 2",
            "Craft v4",
            0.6486,
        ),
        _ => return Err("unknown confirmation version".into()),
    };
    match version {
        "v3" => {
            candidate["combatLineup"] = json!(2);
            candidate["verticalPlan"] = json!(1);
        }
        "v4" => {
            candidate["itemTable"] = json!(1);
            candidate["carouselPreference"] = json!(3);
        }
        _ => candidate["unitTable"] = json!(2),
    }
    let mut changes = json!({});
    for (k, v) in candidate.as_object().ok_or("invalid candidate")? {
        let orig = base.get(k).cloned().unwrap_or(json!(0));
        if orig != *v {
            changes[k] = json!([orig, v]);
        }
    }
    let mut reg = json!({"candidate":label,"changes":changes,"games":games,"developmentScore":development,"passCriterion":"Lower end of the 95% paired bootstrap interval above 0.50.","milestoneCriterion":"Point estimate at or above 0.55."});
    if version == "v3" {
        reg["selectionFirstSeed"] = first.into();
        reg["craftSha256"] = digest(&opponent)?.into();
    } else {
        reg["firstSeed"] = first.into();
        reg["opponent"] = previous.into();
        reg["opponentSha256"] = digest(&opponent)?.into();
    }
    Ok((first, games, candidate, reg, opponent))
}
pub fn run(cfg: &Config, mode: &str, args: &[String]) -> Result<()> {
    let is_confirm = mode.starts_with("craft-confirm-");
    let version = mode.trim_start_matches("craft-confirm-");
    let board = mode == "craft-scoreboard";
    let opt = options(
        args,
        if is_confirm {
            &["--report-only"]
        } else {
            &["--delete-fleet", "--report-only"]
        },
        if is_confirm {
            &["--report", "--archive"]
        } else {
            &["--boat", "--games", "--report", "--archive"]
        },
    )?;
    let get = |k: &str| opt.get(k).and_then(|v| v.last()).copied();
    let home = home(cfg);
    let folder = get("--archive").map(PathBuf::from).unwrap_or_else(|| {
        home.join(if is_confirm {
            format!("confirmation-craft-{version}")
        } else if board {
            "scoreboard".into()
        } else {
            "switch-sweep".into()
        })
    });
    let report_only = opt.contains_key("--report-only");
    if !report_only && get("--archive").is_some() {
        return Err("--archive requires --report-only".into());
    }
    let names = if is_confirm {
        vec![]
    } else {
        plan_names(board)?
    };
    let output = |v: &Value| -> Result<()> {
        if let Some(p) = get("--report") {
            put(Path::new(p), v)?
        } else if !report_only {
            put(&folder.join("report.json"), v)?
        };
        println!("{}", serde_json::to_string_pretty(v).unwrap());
        Ok(())
    };
    if report_only {
        if is_confirm {
            return output(&placement(
                array(&read(&folder.join("games.json"))?)?,
                true,
            )?);
        }
        let previous = if folder.join("report.json").is_file() {
            read(&folder.join("report.json"))?
        } else {
            json!({})
        };
        let reg = read(&folder.join("manifest.json"))?;
        let mut incomplete = BTreeSet::new();
        for name in &names {
            let expect = if board {
                reg["gamesPerArm"].as_u64()
            } else if name.starts_with("milestone-") {
                Some(1024)
            } else {
                reg["gamesPerSwitch"].as_u64()
            }
            .ok_or("missing campaign schedule")?;
            if shard_rows(&folder.join(name))?.len() as u64 != expect {
                incomplete.insert(name.clone());
            }
        }
        return output(&sweep_report(
            &folder,
            &names,
            board,
            &incomplete,
            previous["seconds"].as_u64().unwrap_or(0),
        )?);
    }
    let parse = |key: &str, default: u64| -> Result<u64> {
        get(key).map_or(Ok(default), |v| {
            v.parse().map_err(|_| format!("invalid {key}"))
        })
    };
    let mut cfg = cfg.clone();
    let now = Instant::now();
    let replay = home.join("replay-boards.json");
    if is_confirm {
        let (first, games, candidate, mut reg, opponent) = confirmation(&cfg, &home, version)?;
        if games == 0 || games % 64 != 0 || first < 1_000_000 {
            return Err("invalid sealed confirmation schedule".into());
        }
        fs::create_dir(&folder).map_err(|e| {
            format!(
                "could not reserve confirmation directory {}: {e}",
                folder.display()
            )
        })?;
        let binary = if local() {
            worker(&cfg)
        } else {
            cfg.worker.clone()
        };
        reg["bundleSha256"] = digest(&binary)?.into();
        put(&folder.join("registration.json"), &reg)?;
        put(&folder.join(format!("craft-{version}.json")), &candidate)?;
        if version == "v3" {
            cfg.registry = folder.join("fleet.json");
        }
        let n = (games / 64) as usize;
        let c = Campaign {
            cfg: &cfg,
            folder: folder.clone(),
            first,
            per: 64,
            boats: n,
            keep: version != "v3",
            scoreboard: false,
            confirmation: true,
            replays: replay,
            arms: vec![Arm {
                name: "shards".into(),
                candidate,
                opponent,
                anchor: None,
                games,
            }],
        };
        let (rows, _) = c.execute()?;
        if rows.len() as u64 != games
            || rows
                .iter()
                .enumerate()
                .any(|(i, g)| g["seed"] != first + (i / 2) as u64)
        {
            return Err("confirmation did not play sealed seed pairs".into());
        }
        let report = placement(&rows, true)?;
        put(&folder.join("games.json"), &json!(rows))?;
        return output(&report);
    }
    let games = parse("--games", 512)?;
    let boats = parse("--boat", 45)? as usize;
    if boats == 0 || games == 0 || games % 32 != 0 {
        return Err("sweeps require whole 32-game shards and a positive worker count".into());
    }
    let _lock = lock(&folder)?;
    let adopted = policy(&cfg, "baseline")?;
    let base = read(&adopted)?;
    let bench = cfg.root.join("full-match/benchmark");
    let train = bench.join("elite-coach-lineups.json");
    let low = bench.join("ranked-finish-lineups.json");
    let old = craft(&cfg);
    let switches: Value = serde_json::from_str(SWITCHES).unwrap();
    let first = if board { 3900000001 } else { 2400000001 };
    let mut reg = json!({"bundleSha256":digest(&if local(){worker(&cfg)}else{cfg.worker.clone()})?,"baselineSha256":digest(&adopted)?,"seed":first,"shardGames":32,"note":NOTE});
    if board {
        reg["gamesPerArm"] = games.into();
    } else {
        reg["gamesPerSwitch"] = games.into();
        reg["switches"] = switches.clone();
    }
    let manifest = folder.join("manifest.json");
    if manifest.is_file() && read(&manifest)? != reg {
        return Err("registered campaign inputs changed; use a fresh experiment directory or --report-only for archived shards".into());
    }
    put(&manifest, &reg)?;
    let mut arms = vec![];
    for name in &names {
        let low_band = name.contains("1100");
        let anchor = Some(if low_band {
            (low.clone(), "1100,1200")
        } else {
            (train.clone(), "1400,1450")
        });
        let (candidate, opponent, count) = if board {
            let tag = name.rsplit_once('-').unwrap().0;
            let policy = if tag == "old-craft" {
                old.clone()
            } else {
                bench.join(format!("{tag}.json"))
            };
            (read(&policy)?, old.clone(), games)
        } else if name.starts_with("milestone-") {
            (base.clone(), old.clone(), 1024)
        } else {
            let mut p = base.clone();
            p.as_object_mut()
                .ok_or("invalid baseline")?
                .extend(switches[name].as_object().unwrap().clone());
            (p, adopted.clone(), games)
        };
        arms.push(Arm {
            name: name.clone(),
            candidate,
            opponent,
            anchor,
            games: count,
        });
    }
    let c = Campaign {
        cfg: &cfg,
        folder: folder.clone(),
        first,
        per: 32,
        boats,
        keep: !opt.contains_key("--delete-fleet"),
        scoreboard: board,
        confirmation: false,
        replays: replay,
        arms,
    };
    let (_, abandoned) = c.execute()?;
    output(&sweep_report(
        &folder,
        &names,
        board,
        &abandoned,
        now.elapsed().as_secs_f64().round() as u64,
    )?)
}
