//! Replays frozen preparation seeds and compares policy-control swaps and board measurements.
use crate::{
    experiment::{home, options, read, run_game, supports},
    history,
    preparation::{Rounds, arguments, checkpoint, craft, delta, lock, put, signature, stats},
    research_loop::parallel,
};
use pac_fleet::{
    boat::Config,
    bootstrap::{Random, means},
    process::{Result, digest},
    remote::Cloud,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
const SWAPS: [&str; 4] = ["learner", "economy", "roster", "both"];
const LEAVE: [&str; 5] = [
    "anchor-unmasked",
    "anchor-loo-rerolls",
    "anchor-loo-roster",
    "anchor-loo-items",
    "anchor-loo-choices",
];
const FIELDS: [&str; 9] = [
    "level",
    "gold",
    "xp",
    "field",
    "countedField",
    "capacity",
    "stars",
    "bench",
    "completedItems",
];
fn registered(path: &Path, value: &Value) -> Result<()> {
    if path.is_file() {
        if read(path)? != *value {
            return Err(format!(
                "different registered control inputs: {}",
                path.display()
            ));
        }
        return Ok(());
    }
    put(path, value)
}
fn audits(games: &[Value]) -> Result<Value> {
    let mut stages = BTreeMap::<&str, BTreeMap<&str, Vec<&Value>>>::new();
    for game in games {
        for (s, rows) in game["preFightBoards"]
            .as_object()
            .ok_or("missing pre-fight boards")?
        {
            for row in rows.as_array().ok_or("invalid board list")? {
                stages
                    .entry(s)
                    .or_default()
                    .entry(row["policy"].as_str().ok_or("board policy missing")?)
                    .or_default()
                    .push(row);
            }
        }
    }
    if stages
        .get("8")
        .is_none_or(|g| !g.contains_key("challenger") || !g.contains_key("incumbent"))
    {
        return Err("stage 8 requires both policies".into());
    }
    let mut value = json!({});
    for (stage, groups) in stages {
        for (policy, rows) in groups {
            let n = rows.len() as f64;
            let mut values = json!({"seats":rows.len()});
            for key in FIELDS {
                let mut all = rows
                    .iter()
                    .map(|r| {
                        r[key]
                            .as_f64()
                            .ok_or_else(|| format!("missing board statistic {key}"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let sum = all.iter().sum::<f64>();
                all.sort_by(f64::total_cmp);
                values["mean"][key] = (sum / n).into();
                values["median"][key] =
                    ((all[all.len() / 2] + all[(all.len() - 1) / 2]) / 2.).into();
            }
            values["filledCapacity"] = (rows
                .iter()
                .filter(|r| r["countedField"].as_i64() >= r["capacity"].as_i64())
                .count() as f64
                / n)
                .into();
            values["starsPerFieldedUnit"] = (rows
                .iter()
                .map(|r| r["stars"].as_f64().unwrap())
                .sum::<f64>()
                / rows
                    .iter()
                    .map(|r| r["field"].as_f64().unwrap())
                    .sum::<f64>()
                    .max(1.))
            .into();
            value[stage][policy] = values;
        }
    }
    Ok(value)
}
fn summary(games: &[Value], mask: bool) -> Result<(Value, Rounds)> {
    let (mut s, r) = stats(games)?;
    if mask {
        let mut injected = BTreeMap::<String, BTreeMap<String, u64>>::new();
        for g in games {
            for v in g["actionAudit"]
                .as_object()
                .ok_or("missing action audit")?
                .values()
            {
                if ["reposition", "replace", "bench", "move", "switch"]
                    .iter()
                    .any(|k| v["actions"][*k].as_u64().unwrap_or(0) > 0)
                {
                    return Err("movement escaped preparation mask".into());
                }
            }
            for (k, row) in g["controlActions"]
                .as_object()
                .ok_or("missing control actions")?
            {
                let target = injected.entry(k.clone()).or_default();
                for (a, n) in row.as_object().ok_or("invalid control actions")? {
                    *target.entry(a.clone()).or_default() +=
                        n.as_u64().ok_or("invalid action total")?;
                }
            }
        }
        s["injectedActionsByStage"] = json!(injected);
    }
    Ok((s, r))
}
fn contrasts(groups: &BTreeMap<String, Rounds>) -> Result<Value> {
    let seeds = &groups["learner"];
    let mut rows = vec![];
    for seed in seeds.keys() {
        let mut row = [(0_u64, 0_u64); 4];
        for (i, k) in SWAPS.iter().enumerate() {
            row[i] = *groups[*k]
                .get(seed)
                .ok_or("seed mismatch in control arms")?;
        }
        rows.push(row);
    }
    let effects = |sums: [(u64, u64); 4]| {
        let [b, e, r, c] = sums.map(|(n, k)| n as f64 / k as f64);
        [e - b, r - b, c - b, c - r - e + b]
    };
    let add = |mut sums: [(u64, u64); 4], r: &[(u64, u64); 4]| {
        for i in 0..4 {
            sums[i].0 += r[i].0;
            sums[i].1 += r[i].1;
        }
        sums
    };
    let diff = effects(rows.iter().fold([(0, 0); 4], add));
    let mut rng = Random::new(246031);
    let mut draws: [Vec<f64>; 4] = std::array::from_fn(|_| Vec::with_capacity(10000));
    for _ in 0..10000 {
        let it = (0..rows.len()).map(|_| &rows[(rng.random() * rows.len() as f64) as usize]);
        for (i, n) in effects(it.fold([(0, 0); 4], add)).into_iter().enumerate() {
            draws[i].push(n);
        }
    }
    let mut out = json!({});
    for (i, k) in ["economy", "roster", "both", "interaction"]
        .into_iter()
        .enumerate()
    {
        draws[i].sort_by(f64::total_cmp);
        out[k] = json!({"difference":diff[i],"interval95":[draws[i][250],draws[i][9749]]})
    }
    Ok(out)
}
fn placement(left: &[Value], right: &[Value]) -> Result<Value> {
    let l = history::pairs(left)?;
    let r = history::pairs(right)?;
    if l.keys().ne(r.keys()) {
        return Err("unmatched placement seeds".into());
    }
    let v = l
        .values()
        .zip(r.values())
        .map(|(a, b)| a - b)
        .collect::<Vec<_>>();
    let samples = means(&v, 246031, 10000);
    Ok(
        json!({"difference":v.iter().sum::<f64>()/v.len()as f64,"interval95":[samples[250],samples[9749]]}),
    )
}
struct Study<'a> {
    cfg: &'a Config,
    out: PathBuf,
    seed: u64,
    workers: usize,
    lanes: usize,
    cloud: Option<Cloud>,
}
impl Study<'_> {
    fn argv(&self, label: &str, seed: u64, n: u64, dir: &Path, curve: &Path) -> Vec<String> {
        let mut a = arguments(
            self.cfg,
            &checkpoint(self.cfg),
            None,
            seed,
            n,
            self.workers,
            dir,
        );
        a.extend([
            "--capture-opponent-rounds".into(),
            "--capture-action-audit".into(),
            "--capture-both-board-audits".into(),
        ]);
        if label != "original" {
            a.extend([
                format!("--rl-eval-preparation-control={label}"),
                format!("--rl-eval-craft-level-curve={}", curve.display()),
            ]);
        }
        a
    }
    fn schedule(
        &self,
        labels: &[&str],
        pairs: u64,
        curve: &Path,
    ) -> Result<BTreeMap<String, Vec<Value>>> {
        let jobs = (0..pairs)
            .step_by(8)
            .flat_map(|o| {
                labels
                    .iter()
                    .map(move |k| (*k, self.seed + o, (pairs - o).min(8)))
            })
            .collect::<Vec<_>>();
        let rows = Mutex::new(BTreeMap::new());
        parallel(jobs.len(), self.lanes, |i| {
            let (label, seed, n) = jobs[i];
            let dir = self.out.join(label).join(seed.to_string());
            let p = dir.join("validation.json");
            if !p.is_file() {
                if self.cloud.is_none()
                    && !crate::experiment::local()
                    && std::env::var_os("PAC_ALLOW_LOCAL").is_none()
                {
                    return Err(
                        "control-swap requires --boat for fresh shards or PAC_ALLOW_LOCAL=1".into(),
                    );
                }
                run_game(
                    self.cfg,
                    self.cloud.as_ref(),
                    &self.argv(label, seed, n, &dir, curve),
                    &p,
                    None,
                )?;
            }
            let report = read(&p)?;
            let trial = &report["validation"][0];
            if label != "original" {
                let c = &trial["contender"]["controlSwap"];
                let kinds = match label {
                    "anchor-loo-rerolls" => json!(["reroll"]),
                    "anchor-loo-roster" => json!(["buy", "sell"]),
                    "anchor-loo-items" => json!(["equip", "combine"]),
                    "anchor-loo-choices" => json!(["choice", "town"]),
                    _ => Value::Null,
                };
                if c["anchor"] != label.starts_with("anchor")
                    || c["economy"] != matches!(label, "economy" | "both")
                    || c["roster"] != matches!(label, "roster" | "both")
                    || c["learnerKinds"] != kinds
                {
                    return Err("unexpected preparation controller".into());
                }
            }
            let games = trial["results"]
                .as_array()
                .ok_or("missing completed games")?;
            if games.len() != 2 * n as usize
                || games
                    .iter()
                    .enumerate()
                    .any(|(i, g)| g["seed"] != seed + i as u64 / 2)
            {
                return Err("incorrect mirrored seeds".into());
            }
            rows.lock().unwrap().insert((label, seed), games.clone());
            Ok(())
        })?;
        let mut map = BTreeMap::<String, Vec<Value>>::new();
        for ((k, _), v) in rows.into_inner().unwrap() {
            map.entry(k.into()).or_default().extend(v);
        }
        Ok(map)
    }
    fn retries(&self) -> Result<Vec<Value>> {
        let mut rows = vec![];
        for dir in fs::read_dir(&self.out)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
        {
            for d in fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .flatten()
                .map(|e| e.path())
            {
                let f = d.join("simulator-retry.json");
                if f.is_file() {
                    let mut r = read(&f)?;
                    r["arm"] = dir
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .to_string()
                        .into();
                    r["firstNativeSeed"] = d
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .parse::<u64>()
                        .map_err(|e| e.to_string())?
                        .into();
                    rows.push(r);
                }
            }
        }
        rows.sort_by_key(|r| (r["arm"].to_string(), r["firstNativeSeed"].as_u64()));
        Ok(rows)
    }
}
fn existing(dir: &Path) -> Result<Vec<Value>> {
    let mut paths = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|d| d.path().join("validation.json"))
        .filter(|p| p.exists())
        .collect::<Vec<_>>();
    paths.sort();
    let mut games = vec![];
    for p in paths {
        games.extend_from_slice(
            read(&p)?["validation"][0]["results"]
                .as_array()
                .ok_or("missing archived games")?,
        );
    }
    Ok(games)
}
pub fn run(cfg: &Config, args: &[String], probe: bool) -> Result<()> {
    let opt = options(
        args,
        &["--smoke"],
        &["--phase", "--parallel", "--workers", "--boat", "--pairs"],
    )?;
    let get = |k, d| opt.get(k).map_or(d, |v| v[0]);
    let parse = |k, d| get(k, d).parse::<usize>().map_err(|e| e.to_string());
    let phase = get("--phase", "audit");
    let smoke = opt.contains_key("--smoke");
    let boat = parse("--boat", "0")?;
    let workers = parse("--workers", "4")?;
    let parallel = parse("--parallel", "3")?;
    if parallel == 0
        || !(1..=24).contains(&workers)
        || boat > 30
        || boat > 0 && phase != "loo"
        || smoke && !matches!(phase, "loo" | "swap" | "lineup")
        || !matches!(phase, "audit" | "swap" | "lineup" | "interface" | "loo")
    {
        return Err("invalid control-swap settings".into());
    }
    let root = home(cfg);
    let source = root.join("preparation-ablation/manifest.json");
    let manifest = read(&source)?;
    if manifest["checkpointSha256"] != digest(&checkpoint(cfg))?
        || manifest["craftSha256"] != digest(&craft(cfg))?
    {
        return Err("frozen development policy changed".into());
    }
    let base = root.join("preparation-control-swap");
    let out = base.join(match (smoke, phase) {
        (true, "loo") => "loo-smoke",
        (true, "lineup") => "lineup-smoke",
        (true, _) => "smoke",
        (_, p) => p,
    });
    let first = manifest["development"]["firstNativeSeed"]
        .as_u64()
        .ok_or("missing first seed")?;
    let total = manifest["development"]["games"]
        .as_u64()
        .ok_or("missing development games")?
        / 2;
    let pairs = if smoke {
        1
    } else {
        opt.get("--pairs")
            .map(|v| v[0].parse::<u64>().map_err(|e| e.to_string()))
            .transpose()?
            .unwrap_or(total)
            .min(total)
    };
    if pairs == 0 {
        return Err("requires at least one mirrored pair".into());
    }
    let mut study = Study {
        cfg,
        out: out.clone(),
        seed: first,
        workers,
        lanes: parallel,
        cloud: None,
    };
    let curve = match phase {
        "loo" => base.join("lineup/craft-level-curve.json"),
        "interface" => base.join("swap/craft-level-curve.json"),
        _ => out.join("craft-level-curve.json"),
    };
    let labels = match phase {
        "audit" => vec!["original"],
        "interface" => vec!["anchor-unmasked"],
        "loo" => LEAVE.to_vec(),
        _ => {
            let mut labels = SWAPS.to_vec();
            labels.push(if phase == "lineup" {
                "anchor-unmasked"
            } else {
                "anchor"
            });
            labels
        }
    };
    for l in labels {
        supports(cfg, &study.argv(l, first, 1, &out, &curve))?;
    }
    if probe {
        return Ok(());
    }
    let _lock = lock(&out)?;
    if boat > 0 && !smoke && !crate::experiment::local() {
        study.cloud = Some(Cloud::arena(cfg.clone(), &out, boat, 1)?);
        study.lanes = parallel.max(boat + 1);
    }
    let reg = out.join("manifest.json");
    let bundle = signature(cfg, &out, "self-play.cjs")?;
    let source_hash = digest(&source)?;
    let notes: Value = serde_json::from_str(include_str!("control-descriptions.json")).unwrap();
    let report = out.join("report.json");
    if phase == "audit" {
        let all = study.schedule(&["original"], pairs, &curve)?;
        let games = &all["original"];
        let frozen = existing(&root.join("preparation-ablation/development/A"))?;
        let held = |g: &[Value]| {
            let mut x = BTreeMap::<u64, Vec<Value>>::new();
            for r in g {
                x.entry(r["seed"].as_u64().unwrap())
                    .or_default()
                    .push(json!([r["order"], r["opponentRounds"]]));
            }
            x
        };
        if held(games) != held(&frozen) {
            return Err("board audit differs from frozen development outcomes".into());
        }
        return put(
            &report,
            &json!({"developmentManifestSha256":source_hash,"bundleSha256":bundle,"games":games.len(),"matchesOriginal":true,"byStage":audits(games)?,"simulatorRetries":study.retries()?}),
        );
    }
    if phase == "interface" {
        let swap = base.join("swap");
        let s = read(&swap.join("manifest.json"))?;
        if s["developmentManifestSha256"] != source_hash {
            return Err("calibration development seeds changed".into());
        }
        let pairs = s["cappedCraftCalibrationGames"]
            .as_u64()
            .ok_or("missing calibration games")?
            / 2;
        registered(
            &reg,
            &json!({"calibrationSha256":digest(&swap.join("calibration.json"))?,"bundleSha256":bundle,"gamesPerArm":pairs*2,"unchanged":["action cap","preparation order","formation pass","Craft policy"]}),
        )?;
        let all = study.schedule(&["anchor-unmasked"], pairs, &curve)?;
        let unmasked = &all["anchor-unmasked"];
        let masked = existing(&swap.join("anchor"))?;
        let (ms, m) = stats(&masked)?;
        let (us, u) = stats(unmasked)?;
        return put(
            &report,
            &json!({"manifestSha256":digest(&reg)?,"masked":ms,"unmasked":us,"pairedEarlyDelta":delta(&u,&m)?,"stageBoards":{"masked":audits(&masked)?,"unmasked":audits(unmasked)?},"simulatorRetries":study.retries()?}),
        );
    }
    if phase == "loo" {
        let spec = &notes["leave_one_out"];
        let mut arms = spec.clone();
        arms.as_object_mut().unwrap().remove("design");
        registered(
            &reg,
            &json!({"developmentManifestSha256":source_hash,"bundleSha256":bundle,"levelCurveSha256":digest(&curve)?,"gamesPerArm":pairs*2,"primaryStages":[4,13],"design":spec["design"],"arms":arms}),
        )?;
        let games = study.schedule(&LEAVE, pairs, &curve)?;
        let mut result =
            json!({"manifestSha256":digest(&reg)?,"simulatorRetries":study.retries()?});
        let (_, base) = stats(&games[LEAVE[0]])?;
        for a in LEAVE {
            let (s, r) = stats(&games[a])?;
            result["arms"][a] = s;
            result["boardAudit"][a] = audits(&games[a])?;
            if a != LEAVE[0] {
                result["pairedEarlyDeltas"][a] = delta(&r, &base)?;
                result["pairedPlacementDeltas"][a] = placement(&games[a], &games[LEAVE[0]])?;
            }
        }
        return put(&report, &result);
    }
    let audit = base.join("audit/report.json");
    let mut levels = vec![Value::Null; 24];
    if smoke {
        for l in &mut levels[4..] {
            *l = 5.into();
        }
    } else {
        let audited = read(&audit)?;
        if audited["matchesOriginal"] != true || audited["developmentManifestSha256"] != source_hash
        {
            return Err("level curve requires verified development audit".into());
        }
        let mut level = Value::Null;
        for (k, l) in levels.iter_mut().enumerate().skip(4) {
            if let Some(v) =
                audited["byStage"][k.to_string()]["incumbent"]["median"]["level"].as_f64()
            {
                level = ((v + 0.5).floor() as u64).into();
            }
            *l = level.clone();
        }
    }
    put(&curve, &json!(levels))?;
    let mut spec = notes["control_swap"].clone();
    if phase == "swap" {
        for k in ["design", "placement", "anchor"] {
            spec.as_object_mut().unwrap().remove(k);
        }
    }
    spec.as_object_mut().unwrap().extend(json!({"developmentManifestSha256":source_hash,"auditSha256":if smoke{Value::Null}else{digest(&audit)?.into()},"bundleSha256":bundle,"levelCurveSha256":digest(&curve)?,"gamesPerArm":pairs*2,"cappedCraftCalibrationGames":pairs.min(32)*2,"minimumActionableGain":0.1,"primaryStages":[4,13]}).as_object().unwrap().clone());
    registered(&reg, &spec)?;
    let anchor = if phase == "lineup" {
        "anchor-unmasked"
    } else {
        "anchor"
    };
    let anchor_games = study.schedule(&[anchor], pairs.min(32), &curve)?;
    let (calibration, _) = summary(&anchor_games[anchor], phase == "swap")?;
    put(
        &out.join("calibration.json"),
        &json!({"manifestSha256":digest(&reg)?,"cappedCraft":calibration,"simulatorRetries":study.retries()?}),
    )?;
    let g = study.schedule(&SWAPS, pairs, &curve)?;
    let mut result = json!({"manifestSha256":digest(&reg)?,"cappedCraft":calibration,"simulatorRetries":study.retries()?});
    let mut counts = BTreeMap::new();
    for a in SWAPS {
        let (s, r) = summary(&g[a], true)?;
        result["arms"][a] = s;
        counts.insert(a.to_owned(), r);
        result["boardAudit"][a] = audits(&g[a])?;
    }
    result["pairedEarlyDeltas"] = contrasts(&counts)?;
    put(&report, &result)
}
