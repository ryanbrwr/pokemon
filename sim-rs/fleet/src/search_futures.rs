//! Hold out new continuation seeds when retesting changes selected by a search collection.
use crate::search_pilot::{Staging, save};
use pac_fleet::{
    boat::Config,
    bootstrap,
    process::{Result, digest},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
struct Settings {
    collection: PathBuf,
    pool: PathBuf,
    output: PathBuf,
    frozen: PathBuf,
    scripted: PathBuf,
    futures: usize,
    aligned: bool,
    indices: BTreeSet<usize>,
}
impl Settings {
    fn parse(args: &[String]) -> Result<Self> {
        let mut paths = vec![];
        let mut frozen = None;
        let mut scripted = None;
        let mut futures = 32;
        let mut aligned = false;
        let mut indices = BTreeSet::new();
        let mut i = 0;
        while i < args.len() {
            let (key, inline) = args[i]
                .split_once('=')
                .map_or((args[i].as_str(), None), |(k, v)| (k, Some(v)));
            i += 1;
            match key {
                "--phase-aligned" => aligned = true,
                "--root-indices" => {
                    let mut used = false;
                    if let Some(v) = inline {
                        indices.insert(v.parse().map_err(|_| "invalid root index")?);
                        used = true;
                    }
                    while let Some(v) = args.get(i).filter(|v| !v.starts_with('-')) {
                        indices.insert(v.parse().map_err(|_| "invalid root index")?);
                        used = true;
                        i += 1;
                    }
                    if !used {
                        return Err("missing --root-indices values".into());
                    }
                }
                "--futures" | "--frozen" | "--scripted" => {
                    let v = if let Some(v) = inline {
                        v
                    } else {
                        let v = args
                            .get(i)
                            .ok_or_else(|| format!("missing value for {key}"))?;
                        i += 1;
                        v
                    };
                    match key {
                        "--futures" => futures = v.parse().map_err(|_| "invalid future count")?,
                        "--frozen" => frozen = Some(v.into()),
                        _ => scripted = Some(v.into()),
                    }
                }
                k if k.starts_with('-') => return Err(format!("unknown future audit option {k}")),
                v => paths.push(PathBuf::from(v)),
            }
        }
        if paths.len() != 3 || !(2..=128).contains(&futures) {
            return Err("provide COLLECTION POOL OUTPUT and 2 to 128 futures".into());
        }
        let output = paths.pop().unwrap();
        let pool = paths.pop().unwrap();
        let collection = paths.pop().unwrap();
        Ok(Self {
            collection,
            pool,
            output,
            frozen: frozen.ok_or("--frozen is required")?,
            scripted: scripted.ok_or("--scripted is required")?,
            futures,
            aligned,
            indices,
        })
    }
}
fn read(p: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)
        .map_err(|e| e.to_string())
}
fn reports(path: &Path) -> Result<Vec<Value>> {
    fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .lines()
        .filter_map(|l| l.strip_prefix("PAC_RL_SEARCH="))
        .map(|r| serde_json::from_str(r).map_err(|e| e.to_string()))
        .collect()
}
fn root(path: &Path) -> Result<Value> {
    let sample = read(path)?;
    reports(&path.with_extension("log"))?
        .into_iter()
        .find(|r| r["rootHash"] == sample["rootHash"])
        .ok_or_else(|| format!("root hash missing from {}", path.display()))
}
struct Decision {
    original: Value,
    pending: Option<PathBuf>,
    cached: Option<Value>,
}
impl Decision {
    fn load(q: &Settings, path: &Path) -> Result<Self> {
        let original = root(path)?;
        let hash = original["rootHash"].as_str().ok_or("missing root hash")?;
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("invalid root hash".into());
        }
        let logfile = q.output.join(format!("{}.log", &hash[..12]));
        let changed = original["policyIndex"] != original["best"]["index"];
        let cached = if changed && logfile.is_file() {
            reports(&logfile)?.pop()
        } else {
            None
        };
        Ok(Self {
            original,
            pending: (changed && cached.is_none()).then_some(logfile),
            cached,
        })
    }
    fn replay(
        &self,
        q: &Settings,
        config: &Config,
        workspace: &str,
        machine: &str,
        stage: &Staging,
    ) -> Result<Value> {
        let r = &self.original;
        let remote = stage.0.file_name().unwrap().to_str().unwrap();
        let mut log = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.pending.as_ref().unwrap())
            .map_err(|e| e.to_string())?;
        let (code, out, err) = config.call(
            &[
                "push".into(),
                "--no-update".into(),
                "--to".into(),
                format!("/home/user/{workspace}/{remote}"),
                machine.into(),
                stage.0.display().to_string(),
            ],
            45,
        )?;
        writeln!(log, "{out}{err}").map_err(|e| e.to_string())?;
        if code != 0 {
            return Err(format!("failed to stage audit inputs on {machine}"));
        }
        let script = r#"set -eu
data=$1
shift
(cd "$data" && sha256sum -c weights.sha256 >/dev/null)
"$data/pac-worker" "$@" "--output=$data/holdout" >&2
cat "$data/holdout/rl-search.json""#;
        let mut args = vec![
            "exec".into(),
            "--no-update".into(),
            "--timeout".into(),
            "380".into(),
            "--cwd".into(),
            workspace.into(),
            machine.into(),
            "--".into(),
            "sh".into(),
            "-c".into(),
            script.into(),
            "audit".into(),
            remote.into(),
            format!("--rl-search={remote}/checkpoint.json"),
            format!("--search-frozen={remote}/frozen.json"),
            format!("--search-scripted={remote}/scripted.json"),
            "--search-ranked-targets".into(),
            "--workers=12".into(),
            format!("--seed={}", r["seed"]),
            format!("--search-stage={}", r["stage"]),
            format!("--search-seat={}", r["seat"]),
            format!(
                "--search-diagnostic={}",
                r["diagnostic"].as_str().ok_or("invalid diagnostic")?
            ),
            format!(
                "--search-action-indices={},{}",
                r["policyIndex"], r["best"]["index"]
            ),
            format!("--search-future-offset={}", r["futuresPerAction"]),
            format!("--search-futures={}", q.futures),
        ];
        if let Some(t) = r["fieldingTarget"].as_str() {
            args.push(format!("--search-fielding-target={t}"));
        }
        if q.aligned {
            args.push("--search-phase-aligned-futures".into());
        }
        let (code, out, err) = config.call(&args, 395)?;
        let envelope: Value =
            serde_json::from_str(&out).map_err(|e| format!("Boat on {machine}: {e}; {err}"))?;
        let messages = envelope["stderr"].as_str().unwrap_or("");
        writeln!(log, "{err}{messages}").map_err(|e| e.to_string())?;
        if code != 0 || envelope["success"] != true {
            return Err(format!(
                "could not replay holdout for {} on {machine}",
                r["rootHash"]
            ));
        }
        let holdout: Value = serde_json::from_str(
            envelope["stdout"]
                .as_str()
                .ok_or("missing holdout output")?,
        )
        .map_err(|e| e.to_string())?;
        if !messages.lines().any(|l| l.starts_with("PAC_RL_SEARCH=")) {
            writeln!(log, "PAC_RL_SEARCH={holdout}").map_err(|e| e.to_string())?;
        }
        Ok(holdout)
    }
    fn evaluate(
        &self,
        q: &Settings,
        config: &Config,
        workspace: &str,
        machine: &str,
        stage: Option<&Staging>,
    ) -> Result<Value> {
        let r = &self.original;
        let baseline = r["policyIndex"]
            .as_u64()
            .ok_or("invalid selected policy index")?;
        let chosen = r["best"]["index"]
            .as_u64()
            .ok_or("invalid selected action")?;
        if baseline == chosen {
            return Ok(json!({"rootHash":r["rootHash"],"testedChange":false,"gain":0}));
        }
        let h = if let Some(c) = &self.cached {
            c.clone()
        } else {
            self.replay(
                q,
                config,
                workspace,
                machine,
                stage.ok_or("missing staged inputs")?,
            )?
        };
        let seeds = |v: &Value| -> Result<HashSet<i64>> {
            v.as_array()
                .ok_or("invalid future seeds")?
                .iter()
                .map(|n| n.as_i64().ok_or_else(|| "invalid seed".into()))
                .collect()
        };
        let holdout = seeds(&h["futureSeeds"])?;
        if h["rootHash"] != r["rootHash"]
            || h["policyIndex"] != r["policyIndex"]
            || h["phaseAlignedFutures"].as_bool().unwrap_or(false) != q.aligned
            || holdout.len() != q.futures
            || !holdout.is_disjoint(&seeds(&r["futureSeeds"])?)
        {
            return Err("holdout changed the root, decoding, or future streams".into());
        }
        let mut scores = HashMap::new();
        for x in std::iter::once(&h["best"])
            .chain(h["alternatives"].as_array().ok_or("missing alternatives")?)
        {
            let p = x["placements"]
                .as_array()
                .ok_or("missing holdout placements")?;
            if p.len() != q.futures {
                return Err("incomplete holdout".into());
            }
            scores.insert(x["index"].as_u64().ok_or("invalid action index")?, p);
        }
        if scores.len() != 2 || !scores.contains_key(&baseline) || !scores.contains_key(&chosen) {
            return Err("holdout changed the comparison actions".into());
        }
        let mut sum = 0;
        let mut squares = 0;
        for (a, b) in scores[&baseline].iter().zip(scores[&chosen]) {
            let d =
                a.as_i64().ok_or("invalid placement")? - b.as_i64().ok_or("invalid placement")?;
            sum += d;
            squares += d * d;
        }
        let n = q.futures as i64;
        let fraction=|a:i64,b:i64| if a%b==0 {json!(a/b)}else{json!(a as f64/b as f64)};
        Ok(
            json!({"rootHash":r["rootHash"],"testedChange":true,"gain":fraction(sum,n),"pairedVariance":fraction(n*squares-sum*sum,n*(n-1))}),
        )
    }
}
pub fn run(config: &Config, args: &[String]) -> Result<Value> {
    let q = Settings::parse(args)?;
    let plan = read(&q.collection.join("collection-plan.json"))?;
    let parent = read(&q.collection.join("parent.json"))?;
    let checkpoint = PathBuf::from(
        parent["checkpoint"]
            .as_str()
            .ok_or("missing collection checkpoint")?,
    );
    if digest(&checkpoint)? != plan["checkpointSha256"]
        || json!([digest(&q.frozen)?, digest(&q.scripted)?]) != plan["mixedOpponentSha256"]
    {
        return Err(
            "holdout requires the exact model and opponents used to collect the roots".into(),
        );
    }
    let mut paths = if q.indices.is_empty() {
        fs::read_dir(&q.collection)
            .map_err(|e| e.to_string())?
            .map(|p| p.map(|p| p.path()).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|p| p.to_str())
                    .is_some_and(|s| s.starts_with("root-") && s.ends_with(".json"))
            })
            .collect()
    } else {
        q.indices
            .iter()
            .map(|n| q.collection.join(format!("root-{n:03}.json")))
            .collect::<Vec<_>>()
    };
    paths.sort();
    let roots = paths
        .iter()
        .map(|p| Decision::load(&q, p))
        .collect::<Result<Vec<_>>>()?;
    let pool = read(&q.pool)?;
    let workspace = pool["directory"].as_str().ok_or("missing pool directory")?;
    let mut seen = HashSet::new();
    let machines = pool["workers"]
        .as_object()
        .ok_or("missing retained workers")?
        .values()
        .filter_map(Value::as_str)
        .filter(|x| seen.insert(*x))
        .collect::<Vec<_>>();
    if roots.len() < 2 || machines.len() < roots.len() {
        return Err("audit needs at least two roots and one retained worker per root".into());
    }
    fs::create_dir_all(&q.output).map_err(|e| e.to_string())?;
    let stage = if roots.iter().any(|r| r.pending.is_some()) {
        Some(Staging::with_files(vec![
            (&checkpoint, "checkpoint.json".into()),
            (&q.frozen, "frozen.json".into()),
            (&q.scripted, "scripted.json".into()),
            (&config.worker, "pac-worker".into()),
        ])?)
    } else {
        None
    };
    let rows = std::thread::scope(|scope| {
        let q = &q;
        let stage = stage.as_ref();
        let jobs = roots
            .iter()
            .zip(machines)
            .map(|(r, m)| scope.spawn(move || r.evaluate(q, config, workspace, m, stage)))
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|h| h.join().map_err(|_| "future audit thread panicked")?)
            .collect::<Result<Vec<_>>>()
    })?;
    let gains = rows
        .iter()
        .map(|r| r["gain"].as_f64().unwrap())
        .collect::<Vec<_>>();
    let samples = bootstrap::means(&gains, 307193, 8000);
    let report = json!({"roots":rows.len(),"testedChanges":rows.iter().filter(|r|r["testedChange"]==true).count(),"futuresPerAction":q.futures,"phaseAligned":q.aligned,"meanPlacementGain":gains.iter().sum::<f64>()/gains.len() as f64,"interval95":[samples[200],samples[7800]],"decisions":rows});
    save(&q.output.join("report.json"), &report)?;
    Ok(report)
}
