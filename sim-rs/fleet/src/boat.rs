use super::process::{Result, invoke, write_atomic};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Config {
    pub root: PathBuf,
    pub cli: PathBuf,
    pub registry: PathBuf,
    pub worker: PathBuf,
}
impl Config {
    pub fn load() -> Result<Self> {
        let root = std::env::var_os("PAC_FLEET_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let cwd = std::env::current_dir().unwrap_or_default();
                cwd.ancestors()
                    .find(|p| p.join("sim-rs/Cargo.toml").exists())
                    .unwrap_or(&cwd)
                    .to_owned()
            });
        let path = |name, default: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .unwrap_or_else(|| root.join(default))
        };
        Ok(Self {
            cli: path("PAC_BOAT_CLI", ".full-build/boat/boat"),
            registry: path("PAC_FLEET_REGISTRY", ".full-build/experiments/fleet.json"),
            worker: path(
                "PAC_FLEET_LINUX_WORKER",
                "sim-rs/fleet/dist/linux-x64/pac-worker",
            ),
            root,
        })
    }
    pub fn call(&self, args: &[String], secs: u64) -> Result<(i32, String, String)> {
        invoke(
            Command::new(&self.cli).current_dir(&self.root).args(args),
            Duration::from_secs(secs),
        )
    }
    pub fn ok(&self, args: &[&str], secs: u64) -> Result<String> {
        let (code, out, err) = self.call(
            &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            secs,
        )?;
        if code != 0 {
            return Err(format!("Boat {} exited {code}: {err}{out}", args[0]));
        }
        Ok(out)
    }
    pub fn registered(&self) -> Result<Vec<String>> {
        match fs::read(&self.registry) {
            Ok(b) => {
                let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
                serde_json::from_value(v["machines"].clone()).map_err(|e| e.to_string())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn list(&self, idle: bool) -> Result<HashSet<String>> {
        let s = self.ok(&["list", "--json", "--no-update"], 20)?;
        let v: Value = serde_json::from_str(&s).map_err(|e| e.to_string())?;
        Ok(v["sandboxes"]
            .as_array()
            .ok_or("Boat list missing sandboxes")?
            .iter()
            .filter(|v| !idle || v["state"] == "idle")
            .filter_map(|v| v["id"].as_str().map(String::from))
            .collect())
    }
    fn save(&self, active: &[String], remove: &HashSet<String>) -> Result<()> {
        // Another run may publish its machines while this run is active. Serialize the read/merge/rename.
        let dir = self.registry.parent().ok_or("invalid registry")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let lockfile = self.registry.with_extension("lock");
        let lock = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(lockfile)
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        let result = (|| {
            let mut machines = self.registered()?;
            machines.retain(|m| !remove.contains(m));
            for m in active {
                if !machines.contains(m) {
                    machines.push(m.clone());
                }
            }
            let bytes = serde_json::to_vec(&json!({"workspace":"pac-fleet","machines":machines}))
                .map_err(|e| e.to_string())?;
            write_atomic(&self.registry, &bytes)
        })();
        drop(lock);
        result
    }
    pub fn down(&self) -> Result<usize> {
        let live = self.list(false)?;
        let registered = self.registered()?;
        let mut removed = HashSet::new();
        let mut errors = vec![];
        for machine in registered {
            if live.contains(&machine) {
                if let Err(e) = self.ok(&["delete", "--yes", "--no-update", &machine], 30) {
                    errors.push(e);
                    continue;
                }
            }
            removed.insert(machine);
        }
        self.save(&[], &removed)?;
        if errors.is_empty() {
            Ok(removed.len())
        } else {
            Err(errors.join("\n"))
        }
    }
}
/// Dollar limits enter the CLI as decimal text. Only whole cents may be reserved.
pub fn prepaid_cents(input: &str) -> Result<u64> {
    let value = input.parse::<f64>().map_err(|_| "invalid prepaid cap")?;
    if !value.is_finite() || value < 0. {
        return Err("invalid prepaid cap".into());
    }
    if value == 0. {
        return Ok(0);
    }
    let text = input.trim_start_matches('+');
    let (digits, exp) = if let Some((m, e)) = text.split_once(['e', 'E']) {
        (m, e.parse::<i64>().map_err(|_| "invalid prepaid cap")?)
    } else {
        (text, 0)
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let length = (whole.len() as i64).saturating_add(exp).saturating_add(2);
    if length <= 0 {
        return Ok(0);
    }
    let mut cents = 0u64;
    for byte in whole
        .bytes()
        .chain(fraction.bytes())
        .chain(std::iter::repeat(b'0'))
        .take(length as usize)
    {
        cents = cents
            .saturating_mul(10)
            .saturating_add((byte - b'0') as u64);
        if cents == u64::MAX {
            break;
        }
    }
    Ok(cents)
}
pub fn slots(q: &Value, requested: u64, spent_cents: u64) -> u64 {
    let cap = q["maxActiveSandboxes"]
        .as_u64()
        .unwrap_or(0)
        .saturating_sub(q["activeSandboxes"].as_u64().unwrap_or(0));
    if q["canStart"] != true || q["nextStartDollars"].as_f64().is_none() {
        return 0;
    }
    if q["nextStartDollars"].as_f64() == Some(0.) {
        ["minute", "hour", "day"]
            .iter()
            .fold(requested.min(cap), |n, p| {
                n.min(q["starts"][p]["remaining"].as_u64().unwrap_or(0))
            })
    } else if q["keepGoing"]["enabled"] == true && q["keepGoing"]["capReached"] != true {
        requested
            .min(cap)
            .min(30)
            .min(2000u64.saturating_sub(spent_cents) / 7)
    } else {
        0
    }
}
pub fn shard_games(total: u64, workers: u64, sizes: &[u64]) -> Result<u64> {
    if total == 0 || workers == 0 || sizes.is_empty() || sizes.contains(&0) {
        return Err("games, workers and shard sizes must be positive".into());
    }
    sizes
        .iter()
        .copied()
        .min_by_key(|size| {
            (
                total.div_ceil(*size).div_ceil(workers) as u128 * (*size as u128 * 3 + 16),
                std::cmp::Reverse(*size),
            )
        })
        .ok_or("missing shard sizes".into())
}
#[derive(Default)]
struct State {
    idle: VecDeque<String>,
    active: Vec<String>,
    failed: HashSet<String>,
    created: HashSet<String>,
    booting: bool,
    closing: bool,
    errors: Vec<String>,
}
pub struct Fleet {
    pub config: Config,
    pub inputs: PathBuf,
    pub worker_path: String,
    workspace: PathBuf,
    compressed_install: OnceLock<Result<PathBuf>>,
    controller_hash: Option<String>,
    pub(crate) streams: Option<super::stream::Streams>,
    keep: bool,
    owned_only: bool,
    width: usize,
    state: Mutex<State>,
    cv: Condvar,
    boot: Mutex<Option<thread::JoinHandle<()>>>,
}
impl Fleet {
    pub fn open(
        config: Config,
        inputs: PathBuf,
        count: usize,
        keep: bool,
        width: usize,
    ) -> Result<Arc<Self>> {
        Self::open_for(config, inputs, count, keep, width, None)
    }
    /// Wave starts use their own prepaid allowance and never modify borrowed worker lifetimes.
    pub fn open_for(
        config: Config,
        inputs: PathBuf,
        count: usize,
        keep: bool,
        width: usize,
        wave: Option<WaveStart>,
    ) -> Result<Arc<Self>> {
        if count == 0 || width == 0 {
            return Err("worker count and slots must be positive".into());
        }
        let inputs = inputs.canonicalize().map_err(|e| e.to_string())?;
        let name = inputs
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("invalid input directory")?;
        if name == "pac-worker" || !inputs.is_dir() {
            return Err("invalid input directory".into());
        }
        let live = config.list(true)?;
        let permitted = if let Some(w) = &wave {
            w.workers.clone()
        } else {
            config.registered()?
        };
        let reuse = permitted
            .into_iter()
            .filter(|x| live.contains(x))
            .take(count)
            .collect::<Vec<_>>();
        let workspace = std::env::temp_dir()
            .join(format!(
                "pac-fleet-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ))
            .join("pac-fleet");
        fs::create_dir_all(&workspace).map_err(|e| e.to_string())?;
        let worker_name = format!("pac-worker-{}", super::process::digest(&config.worker)?);
        let worker = workspace.join(&worker_name);
        fs::copy(&config.worker, &worker)
            .map_err(|e| format!("Linux worker {}: {e}", config.worker.display()))?;
        let remote = workspace.join("boot.sh");
        let mut boot = String::from("#!/bin/sh\nset -eu\n");
        if wave.is_none() && std::env::var("PAC_FLEET_SCRIPT_WORKSPACE").as_deref() == Ok("1") {
            stage_script_workspace(&config.root, &workspace)?;
            boot.push_str("sh setup.sh\nln -sfn .upstream .full-upstream\n.upstream/node_modules/.bin/esbuild full-match/self-play.ts --bundle --platform=node --format=cjs --packages=external --tsconfig=tsconfig.full.json --outfile=.native-bundle.cjs --log-level=warning\n");
        }
        boot.push_str(&format!("chmod +x {worker_name}\n./{worker_name} --capabilities >/dev/null\necho PAC_BOAT_WARM_READY\nwhile [ ! -f .wave-stop ]; do sleep 2; done\n"));
        fs::write(remote, boot).map_err(|e| e.to_string())?;
        // Cloud stages only the controller here. A general input directory must still
        // be uploaded in full, even when it happens to contain a controller binary.
        let controller_hash = if name.starts_with("pac-wave-") && inputs.join("pac-fleet").is_file()
            && fs::read_dir(&inputs).map_err(|e| e.to_string())?.count() == 1 {
            Some(super::process::digest(&inputs.join("pac-fleet"))?)
        } else {
            None
        };
        let fleet = Arc::new(Self {
            config,
            compressed_install: OnceLock::new(),
            controller_hash,
            streams: wave.as_ref().filter(|w| w.persistent_stream).map(|_| Default::default()),
            inputs,
            worker_path: format!("/home/user/pac-fleet/{worker_name}"),
            workspace,
            keep,
            owned_only: wave.is_some(),
            width,
            state: Mutex::new(State {
                booting: true,
                ..Default::default()
            }),
            cv: Condvar::new(),
            boot: Mutex::new(None),
        });
        let f = fleet.clone();
        let handle = thread::spawn(move || {
            f.bootstrap(reuse, count, wave.as_ref());
            let mut state = f.state.lock().unwrap();
            state.booting = false;
            f.cv.notify_all();
        });
        *fleet.boot.lock().unwrap() = Some(handle);
        Ok(fleet)
    }
    fn install_existing_worker(&self, id: &str) -> Result<()> {
        let name = self.worker_path.rsplit('/').next().ok_or("invalid worker path")?;
        let hash = name.strip_prefix("pac-worker-").ok_or("invalid worker digest")?;
        let check = r#"test -x "$2" && printf '%s  %s\n' "$1" "$2" | sha256sum -c - >/dev/null"#;
        if self.config.ok(&["exec", "--json", "--no-update", id, "--", "sh", "-ec",
            check, "check-worker", hash, &self.worker_path], 30)
            .ok().and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|reply| reply["success"] == true)
        {
            return Ok(());
        }
        // Boat push accepts directories. Publish from a run-specific staging path so
        // concurrent installs cannot expose partial bytes to a running worker.
        let tag = self.workspace.parent().and_then(|p| p.file_name())
            .ok_or("invalid worker staging directory")?.to_string_lossy();
        let staging = format!("/home/user/pac-fleet/{tag}-install");
        let bundle = self.compressed_install.get_or_init(|| {
            let dir = self.workspace.parent().unwrap().join("install");
            fs::create_dir(&dir).map_err(|e| e.to_string())?;
            super::process::gzip_file(&self.workspace.join(name), &dir.join("worker.gz"))?;
            Ok(dir)
        }).as_ref().map_err(Clone::clone)?;
        self.config.ok(&["push", "--no-update", "--to", &staging, id,
            &bundle.to_string_lossy()], 120)?;
        let staged = format!("{staging}/{name}");
        let publish = r#"gzip -dc "${2%/*}/worker.gz" > "$2" && printf '%s  %s\n' "$1" "$2" | sha256sum -c - >/dev/null && chmod +x "$2" && mv -f "$2" "$3" && rm -f "${2%/*}/worker.gz""#;
        self.config.ok(&["exec", "--no-update", id, "--", "sh", "-ec",
            publish, "install-worker", hash, &staged, &self.worker_path], 60)?;
        Ok(())
    }

    fn install(&self, id: &str, existing: bool) -> Result<()> {
        if !self.owned_only {
            // Every run that uses a worker gives it one more hour, so an unused fleet stops on its own.
            self.config.ok(&["extend", "--ttl", "3600", "--no-update", id], 20)?;
        }
        let dest = format!(
            "/home/user/pac-fleet/{}",
            self.inputs.file_name().unwrap().to_string_lossy()
        );
        let mut reused = false;
        if existing && let Some(hash) = &self.controller_hash {
            let worker_hash = self.worker_path.rsplit_once("pac-worker-")
                .ok_or("invalid worker path")?.1;
            let cached = format!("/home/user/pac-fleet/controller-{hash}");
            let prepare = r#"test -x "$2" && test -x "$4" && printf '%s  %s\n' "$1" "$2" "$3" "$4" | sha256sum -c - >/dev/null && mkdir -p "$5" && ln -sf "$4" "$5/pac-fleet""#;
            reused = if let Some(streams) = &self.streams {
                let args = ["sh", "-ec", prepare, "reuse-wave", worker_hash, &self.worker_path, hash, &cached, &dest]
                    .into_iter().map(str::to_owned).collect::<Vec<_>>();
                streams.command(&self.config.cli, id, &args, 30).is_ok()
            } else {
                self.config.ok(&["exec", "--json", "--no-update", id, "--", "sh", "-ec",
                prepare, "reuse-wave", worker_hash, &self.worker_path, hash, &cached, &dest], 30)
                .ok().and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .is_some_and(|reply| reply["success"] == true)
            };
        }
        if !reused {
            if existing {
                self.install_existing_worker(id)?;
            }
            self.config.ok(&["push", "--no-update", "--to", &dest, id,
                &self.inputs.to_string_lossy()], 120)?;
            if let Some(hash) = &self.controller_hash {
                let cached = format!("/home/user/pac-fleet/controller-{hash}");
                let publish = r#"printf '%s  %s\n' "$1" "$2/pac-fleet" | sha256sum -c - >/dev/null && ln -f "$2/pac-fleet" "$2/controller-stage" && mv -f "$2/controller-stage" "$3""#;
                self.config.ok(&["exec", "--no-update", id, "--", "sh", "-ec", publish,
                    "publish-controller", hash, &dest, &cached], 60)?;
            }
        }
        let mut s = self.state.lock().unwrap();
        s.active.push(id.to_owned());
        s.idle.extend((0..self.width).map(|_| id.to_owned()));
        self.cv.notify_all();
        Ok(())
    }
    fn record_error(&self, e: String) {
        self.state.lock().unwrap().errors.push(e);
    }
    fn boot_one(&self) -> Result<()> {
        let out = self
            .workspace
            .parent()
            .unwrap()
            .join(format!("boot-{:?}.log", thread::current().id()));
        let log = fs::File::create(&out).map_err(|e| e.to_string())?;
        let mut c = Command::new(&self.config.cli)
            .current_dir(&self.config.root)
            .args([
                "run",
                "--personal",
                "--no-env",
                "--type",
                "xlarge",
                "--timeout",
                "1200",
                "--no-update",
                "--push",
            ])
            .arg(&self.workspace)
            .args(["--keep", "--", "sh", "boot.sh"])
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let result = (|| {
            let deadline = Instant::now() + Duration::from_secs(900);
            let mut reader = fs::File::open(&out).map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            let mut id = None;
            loop {
                reader.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                let text = String::from_utf8_lossy(&buf);
                if id.is_none() {
                    id = text
                        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                        .find(|s| s.starts_with("bx_") && s.len() > 3)
                        .map(String::from);
                    if let Some(id) = &id {
                        self.state.lock().unwrap().created.insert(id.clone());
                    }
                }
                if let Some(id) = &id
                    && text.contains("PAC_BOAT_WARM_READY")
                {
                    return self.install(id, false);
                }
                if self.state.lock().unwrap().closing
                    || Instant::now() > deadline
                    || c.try_wait().map_err(|e| e.to_string())?.is_some()
                {
                    return Err(format!(
                        "worker failed to become ready: {}",
                        text.chars()
                            .rev()
                            .take(500)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect::<String>()
                    ));
                }
                thread::sleep(Duration::from_millis(250));
            }
        })();
        let _ = c.kill();
        let _ = c.wait();
        result
    }
    fn bootstrap(&self, reuse: Vec<String>, count: usize, wave: Option<&WaveStart>) {
        let pending = Mutex::new(reuse.iter());
        thread::scope(|scope| {
            for _ in 0..reuse.len().min(60) {
                scope.spawn(|| {
                    while let Some(id) = { let mut queue = pending.lock().unwrap(); queue.next() } {
                        if (self.keep || self.owned_only) && self.state.lock().unwrap().closing {
                            break;
                        }
                        if let Err(e) = self.install(id, true) {
                            self.record_error(e)
                        }
                    }
                });
            }
        });
        let mut remaining = count.saturating_sub(self.state.lock().unwrap().active.len());
        if wave.is_some_and(|w| w.shared) {
            return;
        }
        let mut spent = 0;
        let deadline = Instant::now() + Duration::from_secs(900);
        while remaining > 0 && Instant::now() < deadline && !self.state.lock().unwrap().closing {
            let q = self
                .config
                .ok(&["limits", "--all", "--json", "--no-update"], 10)
                .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()));
            let q = match q {
                Ok(q) => q,
                Err(e) => {
                    self.record_error(e);
                    break;
                }
            };
            let requested = remaining.min(30) as u64;
            let (n, charge) = if let Some(w) = wave {
                let available = w.prepaid.saturating_sub(match w.reserved() {
                    Ok(v) => v,
                    Err(e) => {
                        self.record_error(e);
                        break;
                    }
                });
                let (n, charge) = training_slots(&q, requested, available);
                if charge > 0 {
                    if let Err(e) = w.reserve(charge * n) {
                        self.record_error(e);
                        break;
                    }
                }
                (n as usize, charge)
            } else {
                (slots(&q, requested, spent) as usize, 7)
            };
            if n == 0 && self.state.lock().unwrap().active.is_empty() {
                self.record_error("Boat cannot start workers".into());
                break;
            }
            if q["nextStartDollars"].as_f64().unwrap_or(0.) > 0. {
                spent += n as u64 * charge;
            }
            thread::scope(|scope| {
                for _ in 0..n {
                    scope.spawn(|| {
                        if let Err(e) = self.boot_one() {
                            self.record_error(e)
                        }
                    });
                }
            });
            remaining -= n;
            let state = self.state.lock().unwrap();
            if state.errors.len() >= 5 && state.active.is_empty() {
                break;
            }
            if remaining > 0 {
                let _guard = self
                    .cv
                    .wait_timeout_while(
                        state,
                        Duration::from_secs(if n == 0 { 20 } else { 62 }),
                        |s| !s.closing,
                    )
                    .unwrap();
            }
        }
    }
    pub fn info(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({"machines":s.active,"booting":s.booting,"errors":s.errors,"created":s.created.len()})
    }
    pub fn ready_capacity(&self) -> usize {
        let guard = self.state.lock().unwrap();
        let state = self
            .cv
            .wait_while(guard, |s| s.booting && !s.closing)
            .unwrap();
        state.active.len() * self.width
    }
    pub fn acquire(&self, timeout: u64) -> Result<String> {
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let mut s = self.state.lock().unwrap();
        loop {
            if s.closing {
                return Err("fleet closed".into());
            }
            while let Some(id) = s.idle.pop_front() {
                if !s.failed.contains(&id) {
                    return Ok(id);
                }
            }
            if !s.booting && s.active.is_empty() {
                return Err(format!("no available workers: {}", s.errors.join("; ")));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("timed out waiting for worker".into());
            }
            s = self.cv.wait_timeout(s, remaining).unwrap().0;
        }
    }
    pub fn retire(&self, id: &str, err: String) {
        let mut s = self.state.lock().unwrap();
        s.failed.insert(id.to_string());
        s.active.retain(|x| x != id);
        s.errors.push(err);
        self.cv.notify_all();
    }
    pub fn release(&self, id: &str) {
        let mut s = self.state.lock().unwrap();
        if s.active.iter().any(|x| x == id) {
            s.idle.push_back(id.into());
            self.cv.notify_all();
        }
    }
    pub fn run(&self, script: &str, name: &str, args: &[String], secs: u64) -> Result<String> {
        for _ in 0..4 {
            let id = self.acquire(1200)?;
            let mut cmd = vec![
                "exec".into(),
                "--no-update".into(),
                "--timeout".into(),
                secs.to_string(),
                "--cwd".into(),
                "pac-fleet".into(),
                id.clone(),
                "--".into(),
                "env".into(),
                format!("PAC_WORKER={}", self.worker_path),
                "sh".into(),
                "-c".into(),
                script.into(),
                name.into(),
                self.inputs
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            ];
            if let Ok(env) = std::env::var("PAC_FLEET_SCRIPT_ENV") {
                let values: Vec<String> = serde_json::from_str(&env).map_err(|e| e.to_string())?;
                cmd.splice(10..10, values);
            }
            cmd.extend_from_slice(args);
            let result = self
                .config
                .call(&cmd, secs + 40)
                .and_then(|(code, out, err)| {
                    let frame: Value = serde_json::from_str(
                        out.lines()
                            .filter(|s| !s.trim().is_empty())
                            .next_back()
                            .unwrap_or(""),
                    )
                    .map_err(|e| format!("{e}: {err}"))?;
                    if code != 0 || frame["success"] != true {
                        return Err(format!(
                            "{}: {}",
                            id,
                            frame
                                .get("stderr")
                                .or(frame.get("error"))
                                .unwrap_or(&Value::Null)
                        ));
                    }
                    Ok(frame["stdout"].as_str().unwrap_or("").to_owned())
                });
            match result {
                Ok(out) => {
                    self.release(&id);
                    return Ok(out);
                }
                Err(e) => {
                    let mut s = self.state.lock().unwrap();
                    s.failed.insert(id.clone());
                    s.active.retain(|x| x != &id);
                    s.errors.push(e);
                    self.cv.notify_all();
                }
            }
        }
        Err("shard failed on four Boat workers".into())
    }
    pub fn close(&self) -> Result<()> {
        {
            let mut s = self.state.lock().unwrap();
            s.closing = true;
            self.cv.notify_all();
        }
        if let Some(boot) = self.boot.lock().unwrap().take() {
            boot.join().map_err(|_| "fleet boot thread failed")?;
        }
        let s = self.state.lock().unwrap();
        if self.owned_only {
            let mut errors = vec![];
            for id in &s.created {
                if let Err(e) = self.config.ok(&["delete", "--yes", "--no-update", id], 30) {
                    errors.push(e)
                }
            }
            let _ = fs::remove_dir_all(self.workspace.parent().unwrap());
            return if errors.is_empty() {
                Ok(())
            } else {
                Err(errors.join("\n"))
            };
        }
        let mut remove = s.failed.clone();
        let mut errors = vec![];
        for id in &s.created {
            if !s.active.contains(id) {
                remove.insert(id.clone());
            }
        }
        // install() already gives every active machine a one-hour lifetime before registering it.
        if !self.keep {
            remove.extend(s.active.iter().cloned());
        }
        for id in &remove {
            let args = if self.keep && s.failed.contains(id) && !s.created.contains(id) {
                vec!["extend", "--ttl", "2700", "--no-update", id]
            } else {
                vec!["delete", "--yes", "--no-update", id]
            };
            if let Err(e) = self.config.ok(&args, 30) {
                errors.push(e);
            }
        }
        self.config
            .save(if self.keep { &s.active } else { &[] }, &remove)?;
        let _ = fs::remove_dir_all(self.workspace.parent().unwrap());
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n"))
        }
    }
}

#[derive(Clone)]
pub struct WaveStart {
    pub persistent_stream: bool,
    pub workers: Vec<String>,
    pub shared: bool,
    pub prepaid: u64,
    pub journal: PathBuf,
}
impl WaveStart {
    fn reserved(&self) -> Result<u64> {
        match fs::read_to_string(&self.journal) {
            Ok(s) => s
                .trim()
                .parse::<f64>()
                .map(|n| (n * 100.).round() as u64)
                .map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(e) => Err(e.to_string()),
        }
    }
    fn reserve(&self, cents: u64) -> Result<()> {
        let total = self.reserved()? + cents;
        write_atomic(
            &self.journal,
            format!("{}.{:02}", total / 100, total % 100).as_bytes(),
        )
    }
}
pub fn training_slots(q: &Value, requested: u64, prepaid: u64) -> (u64, u64) {
    if q["canStart"] != true
        || q["nextStartDollars"].as_f64().is_none()
        || q["startWindowFull"]["cause"] == "ceiling"
    {
        return (0, 0);
    }
    if q["nextStartDollars"].as_f64() == Some(0.) {
        return (slots(q, requested, 0), 0);
    }
    if prepaid == 0
        || q["keepGoing"]["enabled"] == true
        || q["subscriptionRemainingSeconds"].as_u64().unwrap_or(0) < 100000
    {
        return (0, 0);
    }
    let price = q["overagePrices"]["startBrackets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| b["dollars"].as_f64())
        .map(|n| (n * 100.).round() as u64)
        .max()
        .unwrap_or(0);
    if price == 0 {
        return (0, 0);
    }
    let balance = (q["packBalanceDollars"].as_f64().unwrap_or(0.) * 100.).round() as u64;
    let capacity = q["maxActiveSandboxes"]
        .as_u64()
        .unwrap_or(0)
        .saturating_sub(q["activeSandboxes"].as_u64().unwrap_or(0));
    (
        requested
            .min(capacity)
            .min(q["starts"]["minute"]["limit"].as_u64().unwrap_or(0))
            .min(prepaid.min(balance) / price),
        price,
    )
}

fn stage_script_workspace(root: &std::path::Path, dest: &std::path::Path) -> Result<()> {
    for name in [
        "engine.ts",
        "preparation.ts",
        "replays.ts",
        "types.ts",
        "tsconfig.full.json",
        "setup.sh",
    ] {
        fs::copy(root.join(name), dest.join(name)).map_err(|e| format!("{name}: {e}"))?;
    }
    for (dir, extension) in [("full-match", "ts"), ("full-match/benchmark", "json")] {
        fs::create_dir_all(dest.join(dir)).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(root.join(dir)).map_err(|e| e.to_string())? {
            let src = entry.map_err(|e| e.to_string())?.path();
            if src.extension().is_some_and(|e| e == extension) {
                fs::copy(&src, dest.join(dir).join(src.file_name().unwrap()))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    for name in ["coach.mjs", "run-native.sh", "build-native-cached.cjs"] {
        fs::copy(
            root.join("full-match").join(name),
            dest.join("full-match").join(name),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod prepaid_tests {
    use super::prepaid_cents;
    #[test]
    fn prepaid_limits_use_decimal_cents() {
        for (amount, cents) in [
            ("0.29", 29),
            ("0.0699999999999999999999", 6),
            ("2.9e-1", 29),
            (".007", 0),
            ("25", 2500),
        ] {
            assert_eq!(prepaid_cents(amount).unwrap(), cents);
        }
        assert!(prepaid_cents("-0.01").is_err());
        assert!(prepaid_cents("NaN").is_err());
    }
}
