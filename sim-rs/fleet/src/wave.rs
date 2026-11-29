use super::boat::{Config, WaveStart};
use super::process::{Result, invoke, write_atomic};
use super::remote::Cloud;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| format!("{}: {e}", path.display()))
}
pub use super::process::digest;
fn put_json(path: &Path, v: &Value) -> Result<()> {
    let mut b = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    b.push(b'\n');
    write_atomic(path, &b)
}
fn canon(path: &str) -> Result<String> {
    Path::new(path)
        .canonicalize()
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|e| format!("{path}: {e}"))
}
fn camel(key: &str) -> String {
    let mut name = String::new();
    for (i, word) in key.split('-').enumerate() {
        if i == 0 {
            name.push_str(word)
        } else {
            let mut chars = word.chars();
            if let Some(c) = chars.next() {
                name.extend(c.to_uppercase());
                name.push_str(chars.as_str());
            }
        }
    }
    name
}
pub struct Wave {
    wave: u64,
    base: String,
    sparring: String,
    seed: u64,
    prepaid_cents: u64,
    options: Value,
    defaults: Value,
}
impl Wave {
    pub fn parse(args: &[String]) -> Result<Self> {
        if args.len() < 4 {
            return Err("train-wave WAVE BASE SPARRING SEED [options]".into());
        }
        let schema: Vec<(Vec<String>, String, Value)> =
            serde_json::from_str(include_str!("wave-options.json")).unwrap();
        let mut opts = json!({});
        let mut by_name = BTreeMap::new();
        for (names, kind, default) in &schema {
            let key = names[0].trim_start_matches("--");
            opts[key] = default.clone();
            for n in names {
                by_name.insert(n.as_str(), (key, kind.as_str()));
            }
        }
        let defaults = opts.clone();
        let mut prepaid_cents = 0;
        let mut i = 4;
        while i < args.len() {
            let (arg, inline) = args[i]
                .split_once('=')
                .map_or((args[i].as_str(), None), |(a, b)| (a, Some(b)));
            let (key, kind) = by_name
                .get(arg)
                .copied()
                .ok_or_else(|| format!("unknown wave option {arg}"))?;
            i += 1;
            if kind == "bool" {
                if inline.is_some() {
                    return Err(format!("{arg} takes no value"));
                }
                opts[key] = true.into();
                continue;
            }
            let mut vals = vec![];
            if let Some(v) = inline {
                vals.push(v);
            }
            while i < args.len()
                && !args[i].starts_with("--")
                && (kind == "paths" || vals.is_empty())
            {
                vals.push(&args[i]);
                i += 1;
            }
            let v = vals
                .first()
                .ok_or_else(|| format!("{arg} requires a value"))?;
            if key == "boat-prepaid-cap" {
                prepaid_cents = super::boat::prepaid_cents(v)?;
            }
            opts[key] = match kind {
                "int" => json!(
                    v.parse::<u64>()
                        .map_err(|_| format!("{arg} requires a nonnegative integer"))?
                ),
                "float" => {
                    let n = v
                        .parse::<f64>()
                        .map_err(|_| format!("{arg} requires a number"))?;
                    if !n.is_finite() {
                        return Err(format!("{arg} requires a finite number"));
                    }
                    json!(n)
                }
                "path" => json!(canon(v)?),
                "paths" => json!(vals.iter().map(|v| canon(v)).collect::<Result<Vec<_>>>()?),
                _ => unreachable!(),
            };
        }
        let wave = Self {
            wave: args[0].parse().map_err(|_| "invalid wave number")?,
            base: canon(&args[1])?,
            sparring: canon(&args[2])?,
            seed: args[3].parse().map_err(|_| "invalid seed")?,
            prepaid_cents,
            options: opts,
            defaults,
        };
        wave.validate()?;
        Ok(wave)
    }
    fn n(&self, k: &str) -> u64 {
        self.options[k].as_u64().unwrap_or(0)
    }
    fn b(&self, k: &str) -> bool {
        self.options[k] == true
    }
    fn f(&self, k: &str) -> f64 {
        self.options[k].as_f64().unwrap_or(0.)
    }
    fn active(&self, k: &str) -> bool {
        let a = &self.options[k];
        let b = &self.defaults[k];
        if a.is_number() && b.is_number() {
            a.as_f64() != b.as_f64()
        } else {
            a != b
        }
    }
    fn validate(&self) -> Result<()> {
        if !(1..=8).contains(&self.n("updates"))
            || ![32, 64, 128].contains(&self.n("games-per-update"))
            || ![4, 8, 16, 32, 64].contains(&self.n("parallel-shards"))
            || self.n("games-per-update") % self.n("parallel-shards") != 0
            || self.n("workers-per-shard") == 0
        {
            return Err("invalid synchronized update/shard schedule".into());
        }
        if self.n("parallel-shards") > self.n("games-per-update") {
            return Err("empty training shards".into());
        }
        if self.n("workers-per-shard") > self.n("games-per-update") / self.n("parallel-shards")
            || self.active("local-worker-budget")
                && self.n("local-worker-budget") < self.n("workers-per-shard")
        {
            return Err("worker count exceeds shard or budget".into());
        }
        if self.active("boat-pool") && !self.b("share-boat-pool") {
            return Err("custom pool requires shared workers".into());
        }
        if (self.b("boat-scp-weights") || self.b("boat-cache-weights"))
            && (!self.b("boat-only") || self.b("boat-inline-weights"))
        {
            return Err("SCP weights require Boat-only training and separate transfer".into());
        }
        if !self.f("boat-hedge-after").is_finite()
            || self.f("boat-hedge-after") < 0.
            || self.f("boat-hedge-after") > 0. && !self.b("boat-only")
        {
            return Err("speculative retries require Boat-only training".into());
        }
        if !(0.0..=1.).contains(&self.f("placement-trace"))
            || !(0.0..=1.).contains(&self.f("decision-trace"))
            || !(0.0..=0.5).contains(&self.f("round-feedback"))
        {
            return Err("invalid training feedback or trace strength".into());
        }
        if self.b("boat-only") && !self.b("boat") {
            return Err("Boat-only training requires --boat".into());
        }
        if self.n("boat-shards-per-vm") == 2
            && (!self.b("boat-dynamic-shards")
                || !self.b("boat-retained-workers")
                || self.n("games-per-update") / self.n("parallel-shards") != 8)
        {
            return Err(
                "Two shards per VM require dynamic retained Boat workers and 8 games per shard."
                    .into(),
            );
        }
        if self.b("boat-persistent-stream") && self.b("boat-scp-weights") {
            return Err("choose either persistent streams or explicit SCP transfer".into());
        }
        if self.b("boat-persistent-stream") && !self.b("boat-retained-workers") {
            return Err("persistent streams require retained Boat workers".into());
        }
        if self.b("boat-retained-workers") && (!self.b("boat-only") || !self.b("share-boat-pool")) {
            return Err("Retained native workers require a shared Boat-only pool".into());
        }
        if self.b("boat-dynamic-shards")
            && (!self.b("boat-only")
                || !self.b("share-boat-pool")
                || self.f("boat-hedge-after") != 0.)
        {
            return Err("dynamic shards require shared Boat-only workers without hedges".into());
        }
        if self.b("share-boat-pool")
            && (!self.active("reuse-boat-wave") || self.f("boat-prepaid-cap") != 0.)
        {
            return Err("shared workers require an earlier wave with no prepaid starts".into());
        }
        if self.active("reuse-boat-wave")
            && (!self.b("boat")
                || self.n("reuse-boat-wave") == 0
                || self.n("reuse-boat-wave") >= self.wave)
        {
            return Err("reuse requires an earlier Boat wave".into());
        }
        if self.f("boat-prepaid-cap") < 0. || self.f("boat-prepaid-cap") > 0. && !self.b("boat") {
            return Err("prepaid cap requires Boat and a nonnegative amount".into());
        }
        if !(0.1..=1.).contains(&self.f("target-temperature"))
            || !(0.0..1.).contains(&self.f("greedy-target-mix"))
            || self.f("greedy-target-mix") != 0. && self.f("target-temperature") != 1.
        {
            return Err("invalid training target mixture".into());
        }
        for k in ["actor-scale", "kind-actor-scale"] {
            if !self.options[k].is_null() && !(self.f(k) > 0. && self.f(k) <= 512.) {
                return Err(format!("{k} must be in (0,512]"));
            }
        }
        if !(0.0..=1.).contains(&self.f("scripted-participation"))
            || !self.active("scripted-opponent") && self.active("scripted-participation")
        {
            return Err("invalid scripted participation".into());
        }
        if self.b("craft-quick") as usize
            + self.b("craft-first") as usize
            + self.b("defer-benchmarks") as usize
            > 1
        {
            return Err("choose one benchmark mode".into());
        }
        Ok(())
    }
    fn spec(&self) -> Result<Value> {
        let mut spec = json!({"updates":self.n("updates"),"gamesPerUpdate":self.n("games-per-update"),"base":self.base,"sparring":self.sparring,"firstSeed":self.seed,"parallelShards":self.n("parallel-shards"),"workersPerShard":self.n("workers-per-shard")});
        for (k, v) in self.options.as_object().unwrap() {
            if !self.active(k) {
                continue;
            }
            match k.as_str() {
                "updates"
                | "games-per-update"
                | "parallel-shards"
                | "workers-per-shard"
                | "local-worker-budget"
                | "extend"
                | "defer-benchmarks"
                | "craft-quick"
                | "craft-first"
                | "require-incumbent" => (),
                "boat-dynamic-shards"
                | "boat-shards-per-vm"
                | "boat-scp-weights"
                | "boat-cache-weights" => {
                    spec[camel(k)] = v.clone();
                    if k == "boat-cache-weights" {
                        spec["boatScpWeights"] = true.into();
                    }
                }
                k if k.starts_with("boat-")
                    || matches!(k, "boat" | "reuse-boat-wave" | "share-boat-pool") =>
                {
                    ()
                }
                "expanded-stage20-town-economy" => spec["stage20TownEconomyOnly"] = true.into(),
                "expanded-early-market" => spec["earlyMarketOnly"] = true.into(),
                "scripted-opponent" => {
                    spec["scriptedOpponentSha256"] = digest(Path::new(v.as_str().unwrap()))?.into()
                }
                "frozen-sparring" | "late-readout-menus" => {
                    spec[camel(k)] = json!(
                        v.as_array()
                            .unwrap()
                            .iter()
                            .map(|p| {
                                let hash = digest(Path::new(p.as_str().unwrap()))?;
                                Ok(if k == "frozen-sparring" {
                                    json!({"path":p,"sha256":hash})
                                } else {
                                    json!(hash)
                                })
                            })
                            .collect::<Result<Vec<_>>>()?
                    );
                }
                _ => spec[camel(k)] = v.clone(),
            }
        }
        Ok(spec)
    }
    fn rollout_options(&self) -> Vec<String> {
        let mut flags = vec![
            "--rl".into(),
            "--rl-full-actions".into(),
            "--rl-gradient-only".into(),
            "--rl-balance-phases".into(),
            format!("--rl-trace={}", self.f("placement-trace")),
            "--generations=1".into(),
            "--validation-games=2".into(),
        ];
        if self.f("round-feedback") == 0. || self.b("both-option-readouts-only") {
            flags.push("--rl-worker-gradients".into());
        }
        for k in [
            "sparring-best-within-kind",
            "terminal-critic",
            "round-feedback-craft-only",
            "train-ranked-targets",
            "balance-preparation-states",
            "advantage-exponential",
            "frozen-placement-credit",
            "craft-placement-credit",
            "decision-trace",
            "round-feedback",
            "target-temperature",
            "greedy-target-mix",
            "prep-reversal-penalty",
            "scripted-seats",
            "learner-seats",
            "late-learners-from-stage",
            "late-learners-through-stage",
            "early-terminal-through",
        ] {
            if self.active(k) {
                let v = &self.options[k];
                flags.push(if v.is_boolean() {
                    format!("--rl-{k}")
                } else {
                    format!("--rl-{k}={v}")
                });
            }
        }
        for (k, flag) in [
            ("both-option-readouts-only", "--both-option-readouts-only"),
            ("expanded-early-market", "--rl-early-market-only"),
            (
                "expanded-stage20-town-economy",
                "--expanded-stage20-town-economy",
            ),
        ] {
            if self.b(k) {
                flags.push(flag.into())
            }
        }
        if self.active("scripted-participation") {
            flags.push(format!(
                "--scripted-participation={}",
                self.f("scripted-participation")
            ));
        }
        if let Some(p) = self.options["scripted-opponent"].as_str() {
            flags.push(format!("--opponent={p}"));
        }
        flags
    }
    fn expected(&self, seed: u64, games: u64, gradient: &Value) -> Result<()> {
        if gradient["games"] != games
            || gradient["seed"] != seed
            || gradient["trace"].as_f64() != Some(self.f("placement-trace"))
        {
            return Err(format!("gradient seed, games or trace differs at {seed}"));
        }
        for k in [
            "sparring-best-within-kind",
            "scripted-seats",
            "learner-seats",
            "early-terminal-through",
            "terminal-critic",
            "greedy-target-mix",
            "train-ranked-targets",
            "advantage-exponential",
            "balance-preparation-states",
            "scripted-participation",
            "frozen-placement-credit",
            "craft-placement-credit",
            "late-learners-from-stage",
            "late-learners-through-stage",
            "target-temperature",
            "decision-trace",
            "round-feedback",
            "round-feedback-craft-only",
            "prep-reversal-penalty",
        ] {
            let key = camel(k);
            let actual = gradient.get(&key).unwrap_or(&self.defaults[k]);
            let expected = &self.options[k];
            if !(actual == expected || actual.is_number() && actual.as_f64() == expected.as_f64()) {
                return Err(format!("gradient {seed}: {key} disagrees with schedule"));
            }
        }
        for (k, key) in [
            ("expanded-early-market", "earlyMarketOnly"),
            ("expanded-stage20-town-economy", "stage20TownEconomyOnly"),
        ] {
            if gradient[key].as_bool().unwrap_or(false) != self.b(k) {
                return Err(format!("gradient {seed}: training scope differs"));
            }
        }
        if gradient["scriptedOpponentHash"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            != self.active("scripted-opponent")
        {
            return Err(format!("gradient {seed}: scripted opponent differs"));
        }
        Ok(())
    }
}
pub(super) fn run_worker(
    worker: &Path,
    root: &Path,
    args: &[String],
    check: bool,
) -> Result<String> {
    if check {
        let mut support = vec!["--supports".into()];
        support.extend_from_slice(args);
        run_worker(worker, root, &support, false)?;
    }
    let (code, out, err) = invoke(
        Command::new(worker).current_dir(root).args(args),
        Duration::from_secs(1200),
    )?;
    if code != 0 {
        return Err(format!("pac-worker failed ({code}): {err}{out}"));
    }
    Ok(out)
}
struct Shard {
    gradient: PathBuf,
    report: Value,
    remote: bool,
}
struct LocalSlots {
    free: std::sync::Mutex<usize>,
    wake: std::sync::Condvar,
}
impl LocalSlots {
    fn run(&self, job: impl FnOnce() -> Result<String>) -> Result<String> {
        let capacity = self.free.lock().unwrap();
        let mut capacity = self.wake.wait_while(capacity, |n| *n == 0).unwrap();
        *capacity -= 1;
        drop(capacity);
        let result = job();
        *self.free.lock().unwrap() += 1;
        self.wake.notify_one();
        result
    }
}
fn shard(
    cloud: Option<&Cloud>,
    slots: &LocalSlots,
    w: &Wave,
    worker: &Path,
    root: &Path,
    batch: &Path,
    model: &str,
    sparring: &str,
    seed: u64,
    games: u64,
    parallel: u64,
) -> Result<Shard> {
    let output = batch.join(format!("seed-{seed}"));
    let gradient = output.join("rl-gradient.json");
    let log = batch.join(format!("{seed}.log"));
    for attempt in 0..2 {
        let result = (|| {
            if !gradient.is_file() {
                fs::create_dir_all(&output).map_err(|e| e.to_string())?;
                let mut args = w.rollout_options();
                args.extend([
                    format!("--rl-checkpoint={model}"),
                    format!("--rl-sparring={sparring}"),
                    format!("--seed={seed}"),
                    format!("--games={games}"),
                    format!("--workers={parallel}"),
                    format!("--output={}", output.display()),
                ]);
                let stdout = if let Some(cloud) = cloud {
                    match cloud.run_timed(&args, &gradient, true) {
                        Ok((out, Some(timing))) => {
                            format!("{out}\nPAC_FLEET_SHARD_TIMING={timing}\n")
                        }
                        Ok((_, None)) => return Err("missing remote shard timing".into()),
                        Err(e) if !w.b("boat-only") => {
                            eprintln!("Boat shard {seed}: {e}; retrying locally");
                            slots.run(|| run_worker(worker, root, &args, true))?
                        }
                        Err(e) => return Err(e),
                    }
                } else {
                    slots.run(|| run_worker(worker, root, &args, true))?
                };
                write_atomic(&log, stdout.as_bytes())?;
            }
            if w.b("boat-only") && !output.join("boat.txt").exists() {
                return Err("Boat-only wave found a local gradient".into());
            }
            w.expected(seed, games, &read_json(&gradient)?)?;
            let logs = fs::read_to_string(&log).map_err(|e| e.to_string())?;
            let report: Value = serde_json::from_str(
                logs.lines()
                    .find_map(|s| s.strip_prefix("PAC_RL_UPDATE="))
                    .ok_or("missing shard report")?,
            )
            .map_err(|e| e.to_string())?;
            if report["lobbies"] != games {
                return Err("incomplete shard report".into());
            }
            Ok(Shard {
                gradient: gradient.clone(),
                report,
                remote: output.join("boat.txt").exists(),
            })
        })();
        if result.is_ok() || attempt == 1 {
            return result;
        }
        for path in [&output, &log] {
            if path.exists() {
                let suffix = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let backup = path.with_file_name(format!(
                    "{}.failed-{suffix}",
                    path.file_name().unwrap().to_string_lossy()
                ));
                fs::rename(path, backup).map_err(|e| e.to_string())?;
            }
        }
    }
    unreachable!()
}
/// Primary and speculative attempts write into separate directories. Only the
/// first completely validated gradient for each seed is published for merging.
fn collect_hedged<F: Fn(usize, &Path) -> Result<Shard> + Sync>(
    batch: &Path,
    first: u64,
    per: u64,
    n: usize,
    timeout: Duration,
    capacity: usize,
    attempt: F,
) -> Result<(Vec<Shard>, usize, usize)> {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    let scratch = batch.join(format!(
        ".attempts-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut accepted: Vec<Option<Shard>> = (0..n).map(|_| None).collect();
    let mut hedged = vec![false; n];
    let mut failures = vec![0; n];
    let mut launched = 0;
    let mut wins = 0;
    let start = Instant::now();
    let result = thread::scope(|scope| {
        let (send, recv) = channel();
        let launch = |i, backup: bool| {
            let send = send.clone();
            let seed = first + i as u64 * per;
            let reusable = !backup
                && batch
                    .join(format!("seed-{seed}/rl-gradient.json"))
                    .is_file();
            let path = if reusable {
                batch.to_path_buf()
            } else {
                scratch.join(if backup { "backup" } else { "primary" })
            };
            let attempt = &attempt;
            scope.spawn(move || {
                let answer = attempt(i, &path);
                let _ = send.send((i, backup, path, answer));
            });
        };
        for i in 0..n {
            launch(i, false);
        }
        let mut remaining = n;
        while remaining > 0 {
            let elapsed = start.elapsed();
            if elapsed >= timeout && remaining <= capacity {
                for i in 0..n {
                    if accepted[i].is_none() && !hedged[i] && launched < capacity {
                        launch(i, true);
                        hedged[i] = true;
                        launched += 1;
                    }
                }
            }
            let message = if elapsed < timeout {
                match recv.recv_timeout(timeout - elapsed) {
                    Ok(v) => v,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(_) => return Err("training attempt channel closed".into()),
                }
            } else {
                recv.recv().map_err(|e| e.to_string())?
            };
            let (i, backup, path, answer) = message;
            if accepted[i].is_some() {
                continue;
            }
            match answer {
                Err(e) => {
                    failures[i] += 1;
                    if !hedged[i] && launched < capacity {
                        launch(i, true);
                        hedged[i] = true;
                        launched += 1;
                    } else if !hedged[i] || failures[i] > 1 {
                        return Err(e);
                    }
                }
                Ok(mut shard) => {
                    let seed = first + i as u64 * per;
                    let dest = batch.join(format!("seed-{seed}"));
                    if path != batch {
                        if dest.exists() {
                            fs::rename(&dest, scratch.join(format!("interrupted-{seed}")))
                                .map_err(|e| e.to_string())?;
                        }
                        fs::rename(
                            path.join(format!("{seed}.log")),
                            batch.join(format!("{seed}.log")),
                        )
                        .map_err(|e| e.to_string())?;
                        fs::rename(shard.gradient.parent().unwrap(), &dest)
                            .map_err(|e| e.to_string())?;
                        shard.gradient = dest.join("rl-gradient.json");
                    }
                    accepted[i] = Some(shard);
                    remaining -= 1;
                    wins += usize::from(backup);
                }
            }
        }
        Ok(())
    });
    if result.is_ok() && scratch.exists() {
        fs::remove_dir_all(&scratch).map_err(|e| e.to_string())?;
    }
    result?;
    Ok((
        accepted.into_iter().map(Option::unwrap).collect(),
        launched,
        wins,
    ))
}
pub fn execute(config: Config, args: &[String], plan: bool) -> Result<()> {
    let w = Wave::parse(args)?;
    let spec = w.spec()?;
    let games = w.n("games-per-update");
    let shards = w.n("parallel-shards");
    let per = games / shards;
    if plan {
        let schedule = (0..w.n("updates"))
            .map(|u| {
                (0..shards)
                    .map(|i| w.seed + u * games + i * per)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        println!(
            "{}",
            json!({"plan":spec,"seeds":schedule,"gamesPerShard":per,"rolloutOptions":w.rollout_options()})
        );
        return Ok(());
    }
    let dist = std::env::var_os("PAC_FLEET_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| config.root.join(".full-build/distributed-rl"));
    let dir = dist.join(format!("wave-{}", w.wave));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let owner = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("runner.lock"))
        .map_err(|e| e.to_string())?;
    owner
        .try_lock()
        .map_err(|_| format!("Wave {} already has a runner", w.wave))?;
    let schedule = dir.join("local-plan.json");
    if schedule.exists() {
        let previous = read_json(&schedule)?;
        let mut normalized = previous.clone();
        if w.b("extend")
            && previous["updates"]
                .as_u64()
                .is_some_and(|u| u < w.n("updates"))
        {
            normalized["updates"] = w.n("updates").into();
        }
        if normalized != spec {
            return Err("the existing wave uses a different schedule".into());
        }
    } else if let Some(path) = w.options["require-incumbent"].as_str()
        && read_json(Path::new(path))?["checkpointSha256"] != digest(Path::new(&w.base))?
    {
        return Err("starting checkpoint differs from registered parent".into());
    }
    put_json(&schedule, &spec)?;
    let count = w.n("updates") * games;
    let count = if count >= 1000 {
        format!("{},{:03}", count / 1000, count % 1000)
    } else {
        count.to_string()
    };
    let label = if w.b("craft-placement-credit") {
        "direct self-play with Craft placement credit"
    } else {
        "direct self-play"
    };
    write_atomic(
        &dir.join("label.txt"),
        format!(
            "Wave {} · {count}-game {label} · shared native gameplay action space\n",
            w.wave
        )
        .as_bytes(),
    )?;
    let worker = std::env::var_os("PAC_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| config.root.join("sim-rs/target/release/pac-worker"));
    let monitor = pac_fleet::live::Monitor::start(
        &config.root,
        "Training",
        format!("Wave {}", w.wave),
        w.n("updates") * games,
    );
    let mut cloud = None;
    if w.b("boat") {
        let prior = w.options["boat-pool"]
            .as_str()
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dist.join(format!("wave-{}/active-boat.json", w.n("reuse-boat-wave")))
            });
        let ids = if w.active("reuse-boat-wave") && prior.is_file() {
            let json = read_json(&prior)?;
            json["workers"]
                .as_object()
                .ok_or("invalid Boat pool registry")?
                .values()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        } else {
            vec![]
        };
        let start = WaveStart {
            persistent_stream: w.b("boat-persistent-stream"),
            workers: ids,
            shared: w.b("share-boat-pool"),
            prepaid: w.prepaid_cents,
            journal: dir.join("boat-reservations.json"),
        };
        match Cloud::open(
            config.clone(),
            &dir,
            (shards.div_ceil(w.n("boat-shards-per-vm"))
                + if w.f("boat-hedge-after") > 0. { 8 } else { 0 }) as usize,
            w.n("boat-shards-per-vm") as usize,
            start,
        ) {
            Ok(mut pool) => {
                pool.inline = w.b("boat-inline-weights") || w.b("boat-persistent-stream");
                pool.scp = w.b("boat-scp-weights") || w.b("boat-cache-weights");
                pool.cache = w.b("boat-cache-weights");
                pool.retained = w.b("boat-retained-workers");
                cloud = Some(pool);
            }
            Err(e) if !w.b("boat-only") => eprintln!("Boat unavailable; continuing locally: {e}"),
            Err(e) => return Err(e),
        }
    }
    let mut checkpoints = vec![w.base.clone()];
    let initial = dir.join("initialized-network");
    let mut init = vec![];
    for (k, name) in [
        ("expanded-critic", "critic"),
        ("expanded-observation", "actor"),
        ("expanded-entities", "entities"),
        ("expanded-move-intents", "move-intents"),
        ("expanded-late-board-effects", "late-board-effects"),
        ("expanded-preparation-revisit", "preparation-revisit"),
        ("expanded-stage20-town-economy", "stage20-town-economy"),
        ("expanded-early-market", "early-market"),
        ("action-effects", "action-effects"),
        ("preparation-history", "preparation-history"),
        ("factorized-actions", "factorized-actions"),
    ] {
        if w.b(k) {
            init.push(format!("--initialize-{name}={}", w.base));
        }
    }
    if !init.is_empty() {
        init.push(format!("--output={}", initial.display()));
        run_worker(&worker, &config.root, &init, true)?;
        checkpoints[0] = initial
            .join("checkpoint.json")
            .to_string_lossy()
            .into_owned();
    }
    let workers = w.n("workers-per-shard");
    let budget = if w.active("local-worker-budget") {
        w.n("local-worker-budget")
    } else {
        16
    };
    let slots = LocalSlots {
        free: std::sync::Mutex::new((budget / workers).max(1) as usize),
        wake: std::sync::Condvar::new(),
    };
    let concurrency = if cloud.is_some() {
        shards as usize
    } else {
        shards.min((budget / workers).max(1)) as usize
    };
    let mut reported_starts = 0;
    for u in 0..w.n("updates") {
        let batch = dir.join(format!("update-{:02}", u + 1));
        fs::create_dir_all(&batch).map_err(|e| e.to_string())?;
        let marker = batch.join("report.json");
        let checkpoint = batch.join("checkpoint.json");
        if marker.exists() {
            let report = read_json(&marker)?;
            if report["games"] != games
                || !checkpoint.exists()
                || report["checkpointFileSha256"]
                    .as_str()
                    .is_some_and(|x| digest(&checkpoint).ok().as_deref() != Some(x))
            {
                return Err(format!("invalid completed update {}", batch.display()));
            }
            monitor.job.record(games, true);
        } else {
            let model = checkpoints.last().unwrap();
            let older = if u >= 2 {
                &checkpoints[u as usize - 2]
            } else {
                &w.sparring
            };
            let opponents = w.options["frozen-sparring"].as_array().map_or_else(
                || vec![older.as_str()],
                |rows| rows.iter().map(|r| r.as_str().unwrap()).collect(),
            );
            let first = w.seed + u * games;
            let start = Instant::now();
            let next = AtomicUsize::new(0);
            let hedge = w.f("boat-hedge-after");
            let (results, hedge_attempts, hedge_wins) = if hedge > 0. {
                let cap = cloud
                    .as_ref()
                    .map_or(0, |c| c.fleet.ready_capacity())
                    .saturating_sub(shards as usize)
                    .min(8);
                let reused = (0..shards)
                    .filter(|i| {
                        batch
                            .join(format!("seed-{}/rl-gradient.json", first + i * per))
                            .is_file()
                    })
                    .count() as u64
                    * per;
                let accepted = collect_hedged(
                    &batch,
                    first,
                    per,
                    shards as usize,
                    Duration::from_secs_f64(hedge),
                    cap,
                    |i, folder| {
                        monitor.job.observe(|| {
                            shard(
                                cloud.as_ref(),
                                &slots,
                                &w,
                                &worker,
                                &config.root,
                                folder,
                                model,
                                opponents[(u as usize + i) % opponents.len()],
                                first + i as u64 * per,
                                per,
                                workers,
                            )
                        })
                    },
                )?;
                monitor.job.record(games - reused, false);
                monitor.job.record(reused, true);
                accepted
            } else {
                let completed = thread::scope(|scope| {
                    let mut jobs = vec![];
                    for _ in 0..concurrency {
                        jobs.push(scope.spawn(|| {
                            let mut out = vec![];
                            loop {
                                let i = next.fetch_add(1, Ordering::Relaxed);
                                if i >= shards as usize {
                                    break;
                                }
                                let reused = batch
                                    .join(format!(
                                        "seed-{}/rl-gradient.json",
                                        first + i as u64 * per
                                    ))
                                    .is_file();
                                let result = monitor.job.observe(|| {
                                    shard(
                                        cloud.as_ref(),
                                        &slots,
                                        &w,
                                        &worker,
                                        &config.root,
                                        &batch,
                                        model,
                                        opponents[(u as usize + i) % opponents.len()],
                                        first + i as u64 * per,
                                        per,
                                        workers,
                                    )
                                });
                                if result.is_ok() {
                                    monitor.job.record(per, reused);
                                }
                                out.push((i, result));
                            }
                            out
                        }));
                    }
                    let mut rows = vec![];
                    for j in jobs {
                        rows.extend(j.join().map_err(|_| "training worker thread failed")?);
                    }
                    rows.sort_by_key(|r| r.0);
                    rows.into_iter().map(|r| r.1).collect::<Result<Vec<_>>>()
                })?;
                (completed, 0, 0)
            };
            let collected = start.elapsed();
            let calibrate = w.f("late-readout-target-kl") > 0.;
            let proposal = if calibrate {
                batch.join(if w.b("both-option-readouts-only") {
                    "both-readouts-proposal.json"
                } else {
                    "late-proposal.json"
                })
            } else {
                checkpoint.clone()
            };
            let mut merge = vec![
                "--merge-gradients".into(),
                model.clone(),
                proposal.to_string_lossy().into_owned(),
                ".65".into(),
            ];
            merge.extend(
                results
                    .iter()
                    .map(|s| s.gradient.to_string_lossy().into_owned()),
            );
            merge.push(format!("--actor-scale={}", w.f("actor-scale")));
            for k in [
                "kind-actor-scale",
                "late-option-readout-only",
                "both-option-readouts-only",
            ] {
                if w.active(k) {
                    merge.push(if w.b(k) {
                        format!("--{k}")
                    } else {
                        format!("--{k}={}", w.f(k))
                    });
                }
            }
            if w.b("expanded-stage20-town-economy") {
                merge.push("--stage20-town-economy-only".into());
            }
            if w.b("expanded-early-market") {
                merge.push("--early-market-only".into());
            }
            if w.active("frozen-sparring") {
                let mut v = json!({});
                for i in 0..shards {
                    v[(first + i * per).to_string()] =
                        opponents[((u + i) as usize) % opponents.len()].into();
                }
                let p = batch.join("sparring-schedule.json");
                put_json(&p, &v)?;
                merge.push(format!("--sparring-schedule={}", p.display()));
            }
            let output = run_worker(&worker, &config.root, &merge, true)?;
            let mut result: Value =
                serde_json::from_str(output.lines().last().ok_or("missing merge report")?)
                    .map_err(|e| e.to_string())?;
            if calibrate {
                let mut args = vec![
                    "--calibrate-readout".into(),
                    model.clone(),
                    proposal.to_string_lossy().into_owned(),
                    checkpoint.to_string_lossy().into_owned(),
                    w.f("late-readout-target-kl").to_string(),
                    "--project-coefficients".into(),
                ];
                if w.b("both-option-readouts-only") {
                    args.extend([
                        "--both-option-readouts-only".into(),
                        format!("--early-target-kl={}", w.f("early-readout-target-kl")),
                    ]);
                }
                args.extend(
                    w.options["late-readout-menus"]
                        .as_array()
                        .ok_or("calibration requires training menus")?
                        .iter()
                        .map(|x| x.as_str().unwrap().into()),
                );
                let out = run_worker(&worker, &config.root, &args, true)?;
                let details: Value = serde_json::from_str(out.lines().last().unwrap_or(""))
                    .map_err(|e| e.to_string())?;
                let key = if w.b("both-option-readouts-only") {
                    "bothReadoutCalibration"
                } else {
                    "lateReadoutCalibration"
                };
                result[key] = details;
                result["unscaledCheckpointHash"] = result
                    .as_object_mut()
                    .unwrap()
                    .remove("checkpointHash")
                    .ok_or("missing proposal hash")?;
            }
            if result["games"] != games {
                return Err("synchronized update has wrong game count".into());
            }
            result["decisions"] = results
                .iter()
                .map(|s| s.report["decisions"].as_u64().unwrap_or(0))
                .sum::<u64>()
                .into();
            result["boatShards"] = results.iter().filter(|s| s.remote).count().into();
            for key in [
                "latePrepDecisions",
                "openingSeatsReached",
                "feedbackDecisions",
                "pvpRounds",
                "pvpWins",
            ] {
                if results.iter().all(|s| s.report[key].is_number()) {
                    result[key] = results
                        .iter()
                        .map(|s| s.report[key].as_u64().unwrap_or(0))
                        .sum::<u64>()
                        .into();
                }
            }
            for (k, key) in [
                ("round-feedback", "roundFeedback"),
                ("round-feedback-craft-only", "roundFeedbackCraftOnly"),
                ("prep-reversal-penalty", "prepReversalPenalty"),
                ("late-learners-from-stage", "lateLearnersFromStage"),
                ("late-learners-through-stage", "lateLearnersThroughStage"),
                ("train-ranked-targets", "trainRankedTargets"),
                ("advantage-exponential", "advantageExponential"),
                ("balance-preparation-states", "balancePreparationStates"),
            ] {
                if w.active(k) {
                    result[key] = w.options[k].clone();
                }
            }
            result["checkpointFileSha256"] = digest(&checkpoint)?.into();
            let elapsed = start.elapsed();
            let sec = |t: Duration| json!((t.as_secs_f64() * 1000.).round() / 1000.);
            result["collectSeconds"] = sec(collected);
            result["mergeSeconds"] = sec(elapsed - collected);
            result["updateSeconds"] = sec(elapsed);
            if hedge > 0. {
                result["hedgeAttempts"] = hedge_attempts.into();
                result["hedgeWins"] = hedge_wins.into();
            }
            result["newBoatStarts"] = cloud
                .as_ref()
                .map_or(0, |c| {
                    c.fleet.info()["created"]
                        .as_u64()
                        .unwrap_or(0)
                        .saturating_sub(reported_starts)
                })
                .into();
            reported_starts += result["newBoatStarts"].as_u64().unwrap_or(0);
            let remote_count = results.iter().filter(|r| r.remote).count();
            for (flag, field) in [
                ("boat-persistent-stream", "persistentStreamBoatShards"),
                ("boat-inline-weights", "inlineBoatShards"),
                ("boat-scp-weights", "scpBoatShards"),
                ("boat-cache-weights", "cachedBoatShards"),
            ] {
                if w.b(flag) {
                    result[field] = remote_count.into();
                }
            }
            if w.b("boat-cache-weights") && !w.b("boat-persistent-stream") {
                result["scpBoatShards"] = remote_count.into();
            }

            if let Some(c) = &cloud {
                c.publish(&dir)?;
            }
            put_json(&marker, &result)?;
            println!("PAC_RL_UPDATE={result}");
        }
        checkpoints.push(checkpoint.to_string_lossy().into_owned());
    }
    write_atomic(
        &dist.join(format!("checkpoint-{}.json", w.wave)),
        &fs::read(checkpoints.last().unwrap()).map_err(|e| e.to_string())?,
    )?;
    match super::gradient_audit::run(&dir) {
        Ok(a) => {
            let mut summary =
                json!({"games":a["trainingGames"],"medianActorCosine":a["medianActorCosine"]});
            if let Some(r) = a.get("medianReadoutCosine") {
                summary["medianReadoutCosine"] = r.clone();
            }
            println!("PAC_RL_GRADIENT_AUDIT={summary}");
        }
        Err(e) => eprintln!(
            "Gradient audit unavailable for completed Wave {}: {e}",
            w.wave
        ),
    }
    monitor.finish();
    if !w.b("defer-benchmarks") {
        super::benchmark::wave(
            &config,
            &dir,
            w.wave,
            &worker,
            cloud.as_ref(),
            w.b("boat-only"),
            budget,
            w.b("craft-quick"),
            w.b("craft-first"),
        )?;
    }
    Ok(())
}

pub fn supports(config: &Config, args: &[String]) -> Result<()> {
    let wave = Wave::parse(args)?;
    let worker = std::env::var_os("PAC_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|| config.root.join("sim-rs/target/release/pac-worker"));
    let mut rollout = vec!["--supports".into()];
    rollout.extend(wave.rollout_options());
    rollout.extend([
        format!("--rl-checkpoint={}", wave.base),
        format!("--rl-sparring={}", wave.sparring),
        format!(
            "--games={}",
            wave.n("games-per-update") / wave.n("parallel-shards")
        ),
        format!("--seed={}", wave.seed),
        format!("--workers={}", wave.n("workers-per-shard")),
        "--output=.".into(),
    ]);
    run_worker(&worker, &config.root, &rollout, false)?;
    if wave.b("boat") && !config.worker.is_file() {
        return Err("verified Linux pac-worker is unavailable".into());
    }
    if wave.b("boat-retained-workers") {
        run_worker(
            &worker,
            &config.root,
            &[
                "--supports".into(),
                "--shard-daemon".into(),
                "--shard-socket=/tmp/pac-probe".into(),
                "--workers=1".into(),
            ],
            false,
        )?;
    }
    if !wave.b("defer-benchmarks") {
        run_worker(
            &worker,
            &config.root,
            &[
                "--supports".into(),
                "--rl-full-actions".into(),
                format!("--rl-eval={}", wave.base),
                format!(
                    "--opponent={}",
                    config
                        .root
                        .join("full-match/benchmark/practice-policy.json")
                        .display()
                ),
                "--rl-eval-best-within-kind".into(),
                "--capture-opponent-rounds".into(),
                "--validation-games=2".into(),
                "--seed=1".into(),
                "--output=.".into(),
            ],
            false,
        )?;
    }
    Ok(())
}
