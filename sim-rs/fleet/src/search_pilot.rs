//! Distributed matched-future search, retaining one assigned worker per root.
use pac_fleet::{
    boat::Config,
    process::{Result, digest, write_atomic},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
fn read(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub(super) fn save(path: &Path, v: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}
#[derive(Default)]
struct Options {
    checkpoint: PathBuf,
    pool: PathBuf,
    output: PathBuf,
    first: i64,
    roots: usize,
    futures: usize,
    focused: bool,
    diag: bool,
    preference: bool,
    commit: bool,
    opening: bool,
    plans: usize,
    stages: Vec<i64>,
    proposers: Vec<PathBuf>,
    mixed: Vec<PathBuf>,
}
impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut q = Self {
            roots: 24,
            futures: 12,
            ..Default::default()
        };
        let mut pos = vec![];
        let mut first = false;
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            let mut value = || {
                let v = args.get(i).ok_or(format!("missing value for {a}"))?;
                i += 1;
                Ok::<_, String>(v)
            };
            match a.as_str() {
                "--first-seed" => {
                    q.first = value()?.parse::<i64>().map_err(|e| e.to_string())?;
                    first = true
                }
                "--roots" | "--futures" | "--preparation-plans" => {
                    let n = value()?.parse::<usize>().map_err(|e| e.to_string())?;
                    match a.as_str() {
                        "--roots" => q.roots = n,
                        "--futures" => q.futures = n,
                        _ => q.plans = n,
                    }
                }
                "--field-stage" => q
                    .stages
                    .push(value()?.parse::<i64>().map_err(|e| e.to_string())?),
                "--mixed-opponents" => {
                    q.mixed.push(value()?.into());
                    q.mixed.push(value()?.into())
                }
                "--preparation-models" => {
                    while i < args.len() && !args[i].starts_with("--") {
                        q.proposers.push(args[i].clone().into());
                        i += 1
                    }
                }
                "--focus-decisions" => q.focused = true,
                "--diagnostics-only" => q.diag = true,
                "--paired-preference" => q.preference = true,
                "--field-on-advance" => q.commit = true,
                "--scripted-opening" => q.opening = true,
                _ if !a.starts_with("--") => pos.push(a.clone()),
                _ => return Err(format!("unknown pilot argument {a}")),
            }
        }
        let categorized = q.diag || q.preference;
        if !first
            || pos.len() != 3
            || q.roots == 0
            || !(2..=64).contains(&q.futures)
            || q.commit && (!q.diag || q.mixed.is_empty())
            || !q.stages.is_empty() && (!q.commit || q.stages.iter().any(|s| !(1..=60).contains(s)))
            || q.opening && (!q.diag || q.mixed.is_empty() || q.commit)
            || q.plans > 0 && (!q.opening || !(2..=8).contains(&q.plans))
            || !q.proposers.is_empty() && q.proposers.len() + 1 != q.plans
            || categorized && (q.focused || !q.commit && q.roots % 3 != 0 || q.diag && q.preference)
            || !q.mixed.is_empty() && (!categorized || !q.commit && q.roots % 6 != 0)
        {
            return Err("invalid search pilot configuration".into());
        }
        q.checkpoint = fs::canonicalize(&pos[0]).map_err(|e| e.to_string())?;
        q.pool = pos[1].clone().into();
        q.output = std::path::absolute(&pos[2]).map_err(|e| e.to_string())?;
        Ok(q)
    }
    fn plan(&self) -> Result<Value> {
        let mut v = json!({"checkpointSha256":digest(&self.checkpoint)?,"firstSeed":self.first,"roots":self.roots,"focused":self.focused});
        for (k, b) in [
            ("diagnosticsOnly", self.diag),
            ("pairedPreferenceTraining", self.preference),
            ("fieldOnAdvance", self.commit),
            ("scriptedOpening", self.opening),
        ] {
            if b {
                v[k] = json!(true)
            }
        }
        if !self.mixed.is_empty() {
            v["mixedOpponentSha256"] = json!(
                self.mixed
                    .iter()
                    .map(|p| digest(p))
                    .collect::<Result<Vec<_>>>()?
            )
        }
        if !self.stages.is_empty() {
            v["fieldStages"] = json!(self.stages)
        }
        if self.plans > 0 {
            v["preparationPlans"] = json!(self.plans)
        }
        if !self.proposers.is_empty() {
            let hashes = self
                .proposers
                .iter()
                .map(|p| digest(p))
                .collect::<Result<Vec<_>>>()?;
            if hashes.iter().collect::<HashSet<_>>().len() != hashes.len()
                || hashes.iter().any(|s| v["checkpointSha256"] == s.as_str())
            {
                return Err("duplicate preparation checkpoints".into());
            }
            v["preparationModelHashes"] = json!(hashes)
        }
        if self.futures != 12 {
            v["futuresPerAction"] = json!(self.futures)
        }
        Ok(v)
    }
}
pub(super) struct Staging(pub(super) PathBuf);
impl Staging {
    pub(super) fn with_files(files: Vec<(&PathBuf, String)>) -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "pac-search-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).map_err(|e| e.to_string())?;
        let stage = Staging(path);
        let mut checks = String::new();
        for (p, n) in files {
            let dst = stage.0.join(&n);
            fs::copy(p, &dst).map_err(|e| e.to_string())?;
            checks.push_str(&format!("{}  {n}\n", digest(&dst)?))
        }
        fs::write(stage.0.join("weights.sha256"), checks).map_err(|e| e.to_string())?;
        Ok(stage)
    }
}
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn sample(
    config: &Config,
    q: &Options,
    i: usize,
    machine: &str,
    workspace: &str,
    stage: &Staging,
    plan: &Value,
) -> Result<PathBuf> {
    let output = q.output.join(format!("root-{i:03}.json"));
    if output.is_file() {
        return Ok(output);
    }
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(output.with_extension("log"))
        .map_err(|e| e.to_string())?;
    let remote = stage.0.file_name().unwrap().to_str().unwrap();
    let categorized = q.diag || q.preference;
    let (code, out, err) = config.call(
        &[
            "push".into(),
            "--no-update".into(),
            "--to".into(),
            format!("/home/user/{workspace}/{remote}"),
            machine.into(),
            stage.0.display().to_string(),
        ],
        35,
    )?;
    writeln!(log, "{out}{err}").map_err(|e| e.to_string())?;
    if code != 0 {
        return Err(format!("failed to stage search weights on {machine}"));
    }
    let mut mode = if categorized {
        ["economy", "field", "items"][i % 3]
    } else {
        "train"
    };
    let mut stages = vec![5, 9, 13, 17, 21];
    let mut common = vec![
        format!("--rl-search={remote}/checkpoint.json"),
        "--search-actions=5".into(),
        "--workers=12".into(),
    ];
    if q.focused {
        stages = vec![9, 13, 17];
        let item = i % 4 == 3;
        common.extend([
            "--search-ranked-targets".into(),
            format!(
                "--search-require-actions={}",
                if item { "equip" } else { "xp,reroll" }
            ),
            format!(
                "--search-prioritize={}",
                if item {
                    "advance,equip,move,switch,combine"
                } else {
                    "advance,reroll,xp,buy,equip"
                }
            ),
        ])
    }
    if categorized {
        stages = vec![5, 9, 13, 17]
    }
    if q.opening {
        stages = vec![17, 20];
        common.extend([
            "--search-scripted-opening".into(),
            "--search-phase-aligned-futures".into(),
        ])
    }
    if q.plans > 0 {
        mode = "plans";
        common.push(format!("--search-preparation-plans={}", q.plans))
    }
    if !q.proposers.is_empty() {
        common.push(format!(
            "--search-preparation-models={}",
            (0..q.proposers.len())
                .map(|n| format!("{remote}/proposer-{n}.json"))
                .collect::<Vec<_>>()
                .join(",")
        ))
    }
    if q.commit {
        mode = "field";
        stages = if q.stages.is_empty() {
            vec![5, 7, 10, 13]
        } else {
            q.stages.clone()
        };
        common.extend([
            "--search-audit-field-on-advance".into(),
            "--search-phase-aligned-futures".into(),
        ])
    }
    let mut target = None;
    if !q.mixed.is_empty() {
        common.extend([
            format!("--search-frozen={remote}/frozen.json"),
            format!("--search-scripted={remote}/scripted.json"),
        ]);
        if mode == "field" {
            let t = if q.commit || (i / 3) % 2 == 0 {
                "field"
            } else {
                "replace"
            };
            common.push(format!("--search-fielding-target={t}"));
            target = Some(t)
        }
    }
    let artifact = if q.diag {
        "rl-search.json"
    } else {
        "rl-search-training.json"
    };
    if mode == "train" {
        common.extend([
            "--search-training-example".into(),
            "--search-futures=6".into(),
        ])
    } else {
        common.extend([
            format!("--search-diagnostic={mode}"),
            "--search-ranked-targets".into(),
            format!("--search-futures={}", q.futures),
        ]);
        if q.preference {
            common.push("--search-preference-example".into())
        }
    }
    let script = r#"set -eu
data=$1
out=$2
file=$3
shift 3
(cd "$data" && sha256sum -c weights.sha256 >/dev/null)
"$data/pac-worker" "$@" "--output=$out" >&2
cat "$out/$file""#;
    for n in 0..if categorized || q.focused { 12 } else { 3 } {
        let seed = q.first + (i * 13 + n) as i64;
        let stage = if q.commit {
            stages[i % stages.len()]
        } else if categorized || q.focused {
            stages[(i + n) % stages.len()]
        } else if n == 0 {
            stages[i % stages.len()]
        } else {
            stages[i % 3]
        };
        let seat = (i + n) % 8;
        let mut exhausted = true;
        for retry in 0..3 {
            let mut cli = vec![
                "exec".into(),
                "--no-update".into(),
                "--timeout".into(),
                "220".into(),
                "--cwd".into(),
                workspace.into(),
                machine.into(),
                "--".into(),
                "sh".into(),
                "-c".into(),
                script.into(),
                "search".into(),
                remote.into(),
                format!("{remote}/result-{seed}-{retry}"),
                artifact.into(),
            ];
            cli.extend(common.clone());
            cli.extend([
                format!("--seed={seed}"),
                format!("--search-stage={stage}"),
                format!("--search-seat={seat}"),
            ]);
            let response = config.call(&cli, 235).and_then(|(_, s, e)| {
                writeln!(log, "{e}").map_err(|e| e.to_string())?;
                serde_json::from_str::<Value>(&s).map_err(|e| e.to_string())
            });
            let msg = match response {
                Ok(m) => m,
                Err(e) => {
                    writeln!(log, "seed {seed}: {e}").map_err(|e| e.to_string())?;
                    continue;
                }
            };
            let stderr = msg["stderr"].as_str().unwrap_or("");
            writeln!(log, "{stderr}").map_err(|e| e.to_string())?;
            if msg["success"] == true {
                let v: Value =
                    serde_json::from_str(msg["stdout"].as_str().ok_or("missing worker output")?)
                        .map_err(|e| e.to_string())?;
                if v["stage"] != stage
                    || q.diag
                        && (v["diagnostic"] != mode
                            || v["seed"] != seed
                            || !v["futureSeeds"]
                                .as_array()
                                .is_some_and(|a| a.len() == q.futures))
                    || !q.diag && v["options"].as_array().is_none_or(|a| a.len() < 2)
                    || q.preference
                        && !v["baselineOption"]
                            .as_u64()
                            .is_some_and(|b| b < v["options"].as_array().map_or(0, Vec::len) as u64)
                    || !q.mixed.is_empty()
                        && q.diag
                        && (v["mixedOpponents"] != true || v["fieldingTarget"].as_str() != target)
                    || q.opening
                        && (v["scriptedOpening"] != true || v["phaseAlignedFutures"] != true)
                    || !q.proposers.is_empty()
                        && v["preparationModelHashes"] != plan["preparationModelHashes"]
                {
                    return Err(format!("inconsistent search sample for seed {seed}"));
                }
                save(&output, &v)?;
                return Ok(output);
            }
            if msg["stderr"].is_string() && msg["timedOut"] != true {
                if !stderr.contains("did not reach that decision")
                    && !stderr.contains("search decision not reached")
                {
                    return Err(format!(
                        "search failed for seed {seed}, see {}",
                        output.with_extension("log").display()
                    ));
                }
                exhausted = false;
                break;
            }
        }
        if exhausted {
            return Err(format!("search transport failed on {machine}"));
        }
    }
    Err(format!(
        "root {i} did not reach a legal preparation decision"
    ))
}
pub fn run(config: &Config, args: &[String]) -> Result<Value> {
    let q = Options::parse(args)?;
    let pool = read(&q.pool)?;
    let workspace = pool["directory"].as_str().ok_or("invalid pool directory")?;
    let mut machines = vec![];
    for m in pool["workers"]
        .as_object()
        .ok_or("invalid worker pool")?
        .values()
    {
        let m = m.as_str().ok_or("invalid worker ID")?;
        if !machines.contains(&m) {
            machines.push(m)
        }
    }
    if machines.len() < q.roots {
        return Err("search requires one retained worker per root".into());
    }
    fs::create_dir_all(&q.output).map_err(|e| e.to_string())?;
    let plan = q.plan()?;
    let plan_path = q.output.join("collection-plan.json");
    if plan_path.exists() && read(&plan_path)? != plan {
        return Err("output belongs to a different search collection".into());
    }
    save(&plan_path, &plan)?;
    let paths = if (0..q.roots).all(|i| q.output.join(format!("root-{i:03}.json")).is_file()) {
        (0..q.roots)
            .map(|i| q.output.join(format!("root-{i:03}.json")))
            .collect()
    } else {
        let mut files = vec![
            (&q.checkpoint, "checkpoint.json".to_string()),
            (&config.worker, "pac-worker".into()),
        ];
        files.extend(
            q.proposers
                .iter()
                .enumerate()
                .map(|(i, p)| (p, format!("proposer-{i}.json"))),
        );
        files.extend(
            q.mixed
                .iter()
                .zip(["frozen.json", "scripted.json"])
                .map(|(p, n)| (p, n.into())),
        );
        let stage = Staging::with_files(files)?;
        std::thread::scope(|scope| {
            let tasks: Vec<_> = machines
                .iter()
                .take(q.roots)
                .enumerate()
                .map(|(i, m)| {
                    let (q, stage, plan) = (&q, &stage, &plan);
                    scope.spawn(move || sample(config, q, i, m, workspace, stage, plan))
                })
                .collect();
            tasks
                .into_iter()
                .map(|j| j.join().map_err(|_| "pilot thread panicked")?)
                .collect::<Result<Vec<_>>>()
        })?
    };
    if q.diag {
        let rows = paths.iter().map(|p| read(p)).collect::<Result<Vec<_>>>()?;
        let report = super::search_summary::summarize(&rows, q.plans > 0, q.commit)?;
        save(&q.output.join("report.json"), &report)?;
        return Ok(report);
    }
    let worker = std::env::var_os("PAC_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| config.root.join("sim-rs/target/release/pac-worker"));
    let mut fit = vec![
        format!("--rl-train-search={}", q.checkpoint.display()),
        format!(
            "--search-samples={}",
            paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        "--rl-target-kl=.01".into(),
        format!("--output={}", q.output.display()),
    ];
    if q.preference {
        fit.push("--search-paired-preferences".into())
    }
    super::wave::run_worker(&worker, &config.root, &fit, true)?;
    Ok(json!({"roots":paths.len(),"output":q.output}))
}
