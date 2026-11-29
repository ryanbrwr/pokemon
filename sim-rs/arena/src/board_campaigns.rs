//! Stage-matched measurements, paired policy comparisons and final-bracket studies.
use crate::{
    experiment::{home, local, options, policy, read, simultaneous_shards},
    preparation::{craft, lock, pinned, put, signature},
    research_campaign::{files, mean},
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
    time::{Duration, Instant},
};

pub(crate) fn spec(mode: &str) -> Value {
    let s: Value = serde_json::from_str(include_str!("board-campaigns.json")).unwrap();
    s[mode].clone()
}
pub(crate) fn rows(dir: &Path) -> Result<Vec<Value>> {
    let mut out = vec![];
    for f in files(dir, ".json")? {
        out.extend(
            read(&f)?
                .as_array_mut()
                .ok_or("invalid shard rows")?
                .drain(..),
        );
    }
    Ok(out)
}
fn fields(row: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|k| row.get(*k).map(|v| ((*k).into(), v.clone())))
            .collect(),
    )
}
fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.)
}
fn av(rows: &[&Value], key: &str) -> f64 {
    mean(&rows.iter().map(|v| num(&v[key])).collect::<Vec<_>>())
}
fn sum(rows: &[&Value], key: &str) -> f64 {
    rows.iter().map(|v| num(&v[key])).sum()
}
fn profile(rows: &[&Value]) -> Value {
    let mut r = json!({});
    for k in [
        "units",
        "oneStar",
        "twoStar",
        "threeStar",
        "finished",
        "tiers",
        "deepTraits",
    ] {
        r[k] = av(rows, k).into();
    }
    let keys = rows
        .iter()
        .flat_map(|r| {
            r["rarity"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, _)| k)
        })
        .collect::<BTreeSet<_>>();
    r["rarity"] = json!({});
    for k in keys {
        r["rarity"][k] = mean(
            &rows
                .iter()
                .map(|v| num(&v["rarity"][k]))
                .collect::<Vec<_>>(),
        )
        .into();
    }
    r
}
pub(crate) fn pair_scores(games: &[Value]) -> Result<Vec<f64>> {
    let mut groups = BTreeMap::<u64, Vec<f64>>::new();
    for g in games {
        let order = g["order"].as_array().ok_or("missing finish order")?;
        let wins = order
            .iter()
            .enumerate()
            .filter(|(_, v)| **v == "challenger")
            .map(|(i, _)| order[i + 1..].iter().filter(|v| **v == "incumbent").count())
            .sum::<usize>();
        groups
            .entry(g["seed"].as_u64().ok_or("missing seed")?)
            .or_default()
            .push(wins as f64 / 16.);
    }
    if groups.is_empty() {
        return Err("empty evaluation shard set".into());
    }
    Ok(groups.values().map(|v| mean(v)).collect())
}
pub(crate) fn placement(games: &[Value]) -> Result<Value> {
    let scores = pair_scores(games)?;
    let b = means(&scores, 246031, 4000);
    Ok(json!({"games":games.len(),"score":mean(&scores),"interval95":[b[100],b[3899]]}))
}
fn boards(games: &[Value], policy: &str, keys: &Value) -> Value {
    let mut out = json!({});
    for stage in [20, 24, 28] {
        let rows = games
            .iter()
            .flat_map(|g| g["anchorBoards"].as_array().into_iter().flatten())
            .filter(|r| r["policy"] == policy && r["stage"] == stage)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            continue;
        }
        let seats = (4 * games.len()) as f64;
        let mut r = json!({"aliveShare":rows.len() as f64/seats,"scoreCountingEliminatedAsZero":sum(&rows,"score")/seats});
        for key in keys.as_array().unwrap() {
            let k = key.as_str().unwrap();
            r[k] = av(&rows, k).into();
        }
        out[stage.to_string()] = r;
    }
    out
}
fn ablation_report(cfg: &Config, games: &[Value], s: &Value) -> Result<Value> {
    let path = cfg
        .root
        .join("full-match/benchmark/elite-coach-lineups.json");
    let anchors = read(&path)?;
    let lineups = anchors
        .as_array()
        .ok_or("invalid anchor set")?
        .iter()
        .filter(|r| (1400. ..1450.).contains(&num(&r["elo"])))
        .collect::<Vec<_>>();
    let mut measures: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for r in &lineups {
        let counts = r["units"]
            .as_array()
            .ok_or("anchor missing units")?
            .iter()
            .map(|u| u["items"].as_array().map_or(0, Vec::len))
            .collect::<Vec<_>>();
        for (k, x) in [
            ("units", counts.len()),
            ("items", counts.iter().sum()),
            ("maxItems", counts.iter().copied().max().unwrap_or(0)),
            ("threeItemUnits", counts.iter().filter(|x| **x >= 3).count()),
            ("unitsWithItems", counts.iter().filter(|x| **x > 0).count()),
        ] {
            measures.entry(k).or_default().push(x as f64);
        }
    }
    let mut r =
        json!({"distinctGames":games.len(),"humanLineups":{"count":lineups.len()},"stages":{}});
    for (key, v) in measures {
        r["humanLineups"][key] = mean(&v).into();
    }
    let profiles = games
        .iter()
        .find_map(|g| g["anchorProfiles"].as_array().filter(|r| !r.is_empty()))
        .ok_or("missing anchor profiles")?;
    r["humanLineups"]["profile"] = profile(&profiles.iter().collect::<Vec<_>>());
    for stage in [24, 28] {
        let rows = games
            .iter()
            .flat_map(|g| g["anchorBoards"].as_array().into_iter().flatten())
            .filter(|v| {
                v["stage"] == stage && v["ablation"].as_array().is_some_and(|a| !a.is_empty())
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Err(format!("missing ablation stage {stage}"));
        }
        let mut v = json!({"boards":rows.len(),"craftBoard":{},"craftProfile":profile(&rows.iter().map(|v|&v["profile"]).collect::<Vec<_>>()),"variants":{}});
        for f in s["stats"].as_array().unwrap() {
            let k = f.as_str().unwrap();
            v["craftBoard"][k] = av(&rows, k).into();
        }
        let mut variants = BTreeMap::<&str, (f64, u64, u64, u64)>::new();
        for row in rows {
            for e in row["ablation"].as_array().unwrap() {
                let fights = e["fights"].as_u64().unwrap_or(0);
                if fights == 0 {
                    continue;
                }
                let t = variants
                    .entry(e["variant"].as_str().ok_or("missing variant")?)
                    .or_default();
                t.0 += num(&e["score"]);
                t.1 += 1;
                t.2 += e["wins"].as_u64().unwrap_or(0);
                t.3 += fights;
            }
        }
        for (name, (score, n, wins, fights)) in variants {
            v["variants"][name] =
                json!({"score":score/n as f64,"winRate":wins as f64/fights as f64,"fights":fights});
        }
        r["stages"][stage.to_string()] = v;
    }
    Ok(r)
}
fn finals(games: &[Value]) -> Result<Value> {
    let mut groups = BTreeMap::<&str, Vec<&Value>>::new();
    for g in games {
        for b in g["finalBracket"]
            .as_array()
            .ok_or("missing final bracket")?
        {
            groups
                .entry(b["bracket"].as_str().ok_or("missing bracket")?)
                .or_default()
                .push(b);
        }
    }
    let mut report = json!({});
    for (k, rows) in groups {
        let fights = sum(&rows, "fights");
        let pr = rows.iter().map(|v| &v["profile"]).collect::<Vec<_>>();
        let mut r = json!({"boards":rows.len(),"fights":fights as u64,"winRate":sum(&rows,"wins")/fights.max(1.),"winRateWithoutItems":sum(&rows,"winsWithoutItems")/fights.max(1.),"finalStage":av(&rows,"stage"),"items":av(&rows,"items"),"ultra":mean(&pr.iter().map(|v|num(&v["rarity"]["ULTRA"])).collect::<Vec<_>>())});
        for f in ["units", "threeStar", "deepTraits", "tiers"] {
            r[f] = av(&pr, f).into();
        }
        report[k] = r;
    }
    Ok(report)
}
fn item_study(games: &[Value]) -> Result<Value> {
    let mut r = json!({"policies":{}});
    for (policy, label) in [("challenger", "craft-v3"), ("incumbent", "old-craft")] {
        let mut stages = json!({});
        for stage in [18, 20, 22, 24] {
            let studies = games
                .iter()
                .flat_map(|g| g["stageMatched"].as_array().into_iter().flatten())
                .filter(|v| v["policy"] == policy && v["stage"] == stage)
                .map(|v| &v["items"])
                .collect::<Vec<_>>();
            if studies.is_empty() {
                continue;
            }
            let mut counts = serde_json::Map::new();
            let mut holders = BTreeMap::<usize, usize>::new();
            for study in &studies {
                for unit in study["census"].as_array().ok_or("missing item census")? {
                    let items = unit[1].as_array().ok_or("bad item census")?;
                    *holders.entry(items.len()).or_default() += 1;
                    for it in items {
                        let k = it.as_str().ok_or("bad item")?;
                        let n = counts.get(k).and_then(Value::as_u64).unwrap_or(0);
                        counts.insert(k.into(), (n + 1).into());
                    }
                }
            }
            let n = studies.len() as f64;
            let mut s = json!({"boards":studies.len(),"winRates":{},"itemsPerBoard":counts.values().map(num).sum::<f64>()/n,"unitsByItemCount":{},"topItems":{}});
            for (k, _) in studies[0].as_object().unwrap() {
                if k != "census" {
                    let fights = studies.iter().map(|v| num(&v[k]["fights"])).sum::<f64>();
                    s["winRates"][k] = (studies.iter().map(|v| num(&v[k]["wins"])).sum::<f64>()
                        / fights.max(1.))
                    .into();
                }
            }
            for (k, v) in holders {
                s["unitsByItemCount"][k.to_string()] = (v as f64 / n).into();
            }
            let mut order = counts.iter().collect::<Vec<_>>();
            order.sort_by(|a, b| num(b.1).total_cmp(&num(a.1)));
            for (k, v) in order.into_iter().take(30) {
                s["topItems"][k] = format!("{:.3}", num(v) / n).parse::<f64>().unwrap().into();
            }
            stages[stage.to_string()] = s;
        }
        r["policies"][label] = stages;
    }
    Ok(r)
}
pub(crate) fn registration(cfg: &Config, out: &Path, legacy: &str, mut input: Value) -> Result<()> {
    input["bundleSha256"] = signature(cfg, out, legacy)?.into();
    let p = out.join("manifest.json");
    if p.is_file() {
        if read(&p)? != input {
            return Err(format!("registered inputs changed in {}", out.display()));
        }
    } else {
        put(&p, &input)?;
    }
    Ok(())
}
pub(crate) struct Session<'a> {
    pub cfg: &'a Config,
    pub binary: PathBuf,
    pub cloud: Option<Cloud>,
}
impl<'a> Session<'a> {
    pub(crate) fn new(cfg: &'a Config, out: &Path, workers: usize, keep: bool) -> Result<Self> {
        if workers == 0 {
            return Err("worker count must be positive".into());
        }
        Ok(Self {
            cfg,
            binary: pinned(cfg, out)?,
            cloud: if local() {
                None
            } else {
                Some(Cloud::research(cfg.clone(), out, workers, 1, keep)?)
            },
        })
    }
    pub(crate) fn play(
        &self,
        args: &[String],
        dir: &Path,
        anchors: Option<(&Path, Option<&str>)>,
        replays: Option<&Path>,
    ) -> Result<Vec<Value>> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let p = dir.join("validation.json");
        if let Some(cloud) = &self.cloud {
            let mut args = args.to_vec();
            if let Some((a, band)) = anchors {
                args.push(format!("--fleet-training-anchors={}", a.display()));
                if let Some(b) = band {
                    args.push(format!("--fleet-anchor-band={b}"));
                }
            }
            if let Some(a) = replays {
                args.push(format!("--fleet-stage-lineups={}", a.display()));
            }
            cloud.run(&args, &p)?;
        } else {
            let mut cmd = Command::new(&self.binary);
            cmd.current_dir(&self.cfg.root).args(args);
            if let Some((a, b)) = anchors {
                cmd.env("PAC_TRAINING_ANCHORS", a);
                if let Some(b) = b {
                    cmd.env("PAC_ANCHOR_BAND", b);
                }
            }
            if let Some(r) = replays {
                cmd.env("PAC_STAGE_LINEUPS", r);
            }
            let (rc, out, err) = invoke(&mut cmd, Duration::from_secs(1200))?;
            if rc != 0 {
                return Err(format!("worker failed: {err}{out}"));
            }
        }
        let mut v = read(&p)?;
        let rows = v["validation"][0]["results"]
            .as_array_mut()
            .ok_or("missing validation results")?;
        Ok(std::mem::take(rows))
    }
}
pub(crate) fn argv(c: &Path, o: &Path, seed: u64, n: u64, dir: &Path) -> Vec<String> {
    vec![
        format!("--candidate={}", c.display()),
        format!("--opponent={}", o.display()),
        format!("--seed={seed}"),
        format!("--validation-games={n}"),
        "--workers=16".into(),
        format!("--output={}", dir.display()),
    ]
}
fn extract(mode: &str, games: &[Value]) -> Result<Value> {
    let mut out = vec![];
    for (i, g) in games.iter().enumerate() {
        match mode {
            "board-profile" if i % 2 == 0 => out.push(fields(
                g,
                if i == 0 {
                    &["seed", "anchorBoards", "anchorProfiles"]
                } else {
                    &["seed", "anchorBoards"]
                },
            )),
            "final-brackets" if i % 2 == 0 => out.push(fields(g, &["seed", "finalBracket"])),
            "board-profile" | "final-brackets" => {}
            "gap" | "vertical" => out.push(fields(g, &["seed", "order", "anchorBoards"])),
            "item-study" => {
                let entries = g["stageMatched"]
                    .as_array()
                    .ok_or("missing stage captures")?
                    .iter()
                    .filter(|r| !r["items"].is_null())
                    .collect::<Vec<_>>();
                out.push(json!({"seed":g["seed"],"stageMatched":entries}));
            }
            _ => {
                let k = if mode.starts_with("unit") {
                    "unitEffects"
                } else {
                    "effects"
                };
                for entry in g["stageMatched"]
                    .as_array()
                    .ok_or("missing stage captures")?
                {
                    if let Some(e) = entry[k].as_object() {
                        let mut obj = fields(entry, &["policy", "stage"]);
                        obj.as_object_mut().unwrap().extend(e.clone());
                        out.push(obj);
                    }
                }
            }
        }
    }
    Ok(Value::Array(out))
}
pub(crate) fn report(cfg: &Config, mode: &str, out: &Path, s: &Value) -> Result<Value> {
    match mode {
        "gap" | "vertical" => {
            let mut r = json!({"arms":{}});
            let mut all = vec![];
            for arm in s["arms"].as_object().unwrap().keys() {
                let g = rows(&out.join(arm))?;
                r["arms"][arm] = json!({"placement":placement(&g)?,"boards":boards(&g,"challenger",&s["fields"])});
                all.extend(g);
            }
            r["plainCraft"] = json!({"boards":boards(&all,"incumbent",&s["fields"])});
            Ok(r)
        }
        "board-profile" => ablation_report(cfg, &rows(&out.join("shards"))?, s),
        "final-brackets" => {
            let mut r = json!({"bands":{}});
            for b in s["bands"].as_object().unwrap().keys() {
                r["bands"][b] = finals(&rows(&out.join(b))?)?;
            }
            Ok(r)
        }
        "item-study" => item_study(&rows(&out.join("replays"))?),
        _ => {
            let (mut boards, mut count) = (0, 0);
            for f in files(&out.join("replays"), ".json")? {
                let v = read(&f)?;
                let rows = v.as_array().ok_or("invalid captured boards")?;
                boards += rows.len();
                for board in rows {
                    count += board["rows"].as_array().ok_or("missing effect rows")?.len();
                }
            }
            Ok(json!({"boards":boards,"measurements":count}))
        }
    }
}
pub fn run(cfg: &Config, mode: &str, args: &[String]) -> Result<()> {
    let opts = options(
        args,
        &["--delete-fleet", "--report-only"],
        &["--boat", "--games"],
    )?;
    let s = spec(mode);
    let out = home(cfg).join(mode);
    let _lock = lock(&out)?;
    let start = Instant::now();
    let craft = craft(cfg);
    let anchors = cfg
        .root
        .join("full-match/benchmark/elite-coach-lineups.json");
    if !opts.contains_key("--report-only") {
        let num = |k: &str, d: usize| -> Result<usize> {
            opts.get(k).map_or(Ok(d), |v| {
                v.last()
                    .unwrap()
                    .parse()
                    .map_err(|_| format!("invalid {k}"))
            })
        };
        let is_gap = matches!(mode, "gap" | "vertical");
        let baseline = if is_gap || mode == "board-profile" { craft.clone() } else { policy(cfg, "baseline")? };
        let n = num("--boat", if is_gap { 60 } else { 45 })?;
        let games = num("--games", 2048)?;
        let seed = s["seed"].as_u64().unwrap();
        let mut specs = vec![];
        let data = out.join(".native-inputs");
        fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let mut manifest = json!({"seed":seed});
        if is_gap || mode == "board-profile" {
            manifest["anchorsSha256"] = digest(&anchors)?.into();
            manifest["craftSha256"] = digest(&craft)?.into();
            manifest["shardGames"] = 64.into();
        } else {
            manifest["baselineSha256"] = digest(&baseline)?.into();
            manifest["bands"] = s["bands"].clone();
        }
        if is_gap {
            let c = read(&craft)?;
            let mut v = read(&home(cfg).join("ladder/finalist-g0-29.json"))?;
            v["combatLineup"] = 2.into();
            let mut changes = json!({});
            for (k, x) in v.as_object().unwrap() {
                let old = c.get(k).cloned().unwrap_or(json!(0));
                if old != *x {
                    changes[k] = json!([old, x])
                }
            }
            manifest["craftV2Changes"] = changes;
            manifest["arms"] = s["arms"].clone();
            put(&out.join("craft-v2.json"), &v)?;
            for (arm, a) in s["arms"].as_object().unwrap() {
                let name = a[0].as_str().unwrap();
                let path = match name {
                    "craft.json" => craft.clone(),
                    "craft-v2.json" => out.join(name),
                    _ => {
                        let mut p = if name == "v2-vertical.json" {
                            v.clone()
                        } else {
                            c.clone()
                        };
                        p["verticalPlan"] = 1.into();
                        if name == "vertical-traits.json" {
                            p["traitValue"] = 15.into();
                        }
                        let path = data.join(name);
                        put(&path, &p)?;
                        path
                    }
                };
                let mut flags = vec!["--capture-anchor-boards".to_string()];
                flags.extend(
                    a[1].as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_str().unwrap().into()),
                );
                specs.push((
                    arm.clone(),
                    path,
                    craft.clone(),
                    flags,
                    a[2].as_u64().unwrap() as usize,
                    Some((anchors.clone(), None)),
                    None,
                ));
            }
        } else if mode == "board-profile" {
            specs.push((
                "shards".into(),
                craft.clone(),
                craft.clone(),
                vec!["--anchor-ablation".into()],
                games,
                Some((anchors.clone(), None)),
                None,
            ));
        } else if mode == "final-brackets" {
            for (b, a) in s["bands"].as_object().unwrap() {
                let actual = if a[0] == "training.json" {
                    anchors.clone()
                } else {
                    cfg.root
                        .join("full-match/benchmark/ranked-finish-lineups.json")
                };
                specs.push((
                    b.clone(),
                    baseline.clone(),
                    baseline.clone(),
                    vec!["--final-brackets".into()],
                    games,
                    Some((actual, a[1].as_str().map(str::to_owned))),
                    None,
                ));
            }
        } else {
            let flag = if mode.starts_with("unit") {
                "--unit-effects"
            } else if mode == "item-study" {
                "--item-study"
            } else {
                "--item-effects"
            };
            specs.push((
                "replays".into(),
                baseline.clone(),
                craft.clone(),
                vec!["--stage-matched".into(), flag.into()],
                games,
                None,
                Some(home(cfg).join("replay-boards.json")),
            ));
        }
        registration(cfg, &out, "self-play.cjs", manifest)?;
        let session = Session::new(cfg, &out, n, !opts.contains_key("--delete-fleet"))?;
        let mut jobs = vec![];
        for (i, (band, _, _, _, games, _, _)) in specs.iter().enumerate() {
            fs::create_dir_all(out.join(band)).map_err(|e| e.to_string())?;
            for offset in (0..games / 2).step_by(32) {
                jobs.push((i, seed + offset as u64));
            }
        }
        parallel(jobs.len(), simultaneous_shards(n), |i| {
            let (k, seed) = jobs[i];
            let (band, c, o, flags, _, anchor, replays) = &specs[k];
            let p = out.join(band).join(format!("{seed}.json"));
            if p.is_file() {
                return Ok(());
            }
            let dir = p.with_extension("work");
            let mut args = argv(c, o, seed - 1000000, 64, &dir);
            args.extend(flags.iter().cloned());
            let v = session.play(
                &args,
                &dir,
                anchor.as_ref().map(|(p, s)| (p.as_path(), s.as_deref())),
                replays.as_deref(),
            )?;
            put(&p, &extract(mode, &v)?)?;
            fs::remove_dir_all(dir).map_err(|e| e.to_string())
        })?;
    }
    let mut r = report(cfg, mode, &out, &s)?;
    r["seconds"] = start.elapsed().as_secs_f64().round().into();
    r["manifestSha256"] = digest(&out.join("manifest.json"))?.into();
    put(&out.join("report.json"), &r)?;
    println!("{r}");
    Ok(())
}
