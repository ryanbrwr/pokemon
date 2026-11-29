//! Transport gradients and checkpoint bytes without loading the JavaScript worker.
use super::{
    boat::{Config, Fleet, WaveStart},
    process::digest,
    process::{Result, invoke, write_atomic},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn pack(bytes: &[u8]) -> Result<String> {
    let mut enc = GzEncoder::new(vec![], Compression::fast());
    enc.write_all(bytes).map_err(|e| e.to_string())?;
    Ok(STANDARD.encode(enc.finish().map_err(|e| e.to_string())?))
}
fn unpack(encoded: &str) -> Result<Vec<u8>> {
    let data = STANDARD.decode(encoded).map_err(|e| e.to_string())?;
    let mut decoder = GzDecoder::new(data.as_slice());
    let mut bytes = vec![];
    decoder.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}
pub fn receive(path: &Path, hash: &str, chunks: &[String]) -> Result<()> {
    let bytes = unpack(&chunks.concat())?;
    use sha2::{Digest, Sha256};
    if format!("{:x}", Sha256::digest(&bytes)) != hash {
        return Err("transferred checkpoint digest does not match".into());
    }
    write_atomic(path, &bytes)
}
pub fn worker_shard(args: &[String], mode: &str) -> Result<()> {
    let evaluation = mode != "worker-shard";
    let mut settings=Vec::new();
    let mut args=args;
    while let Some((key,value))=args.first().and_then(|s|s.split_once('=')){
        let var=match key{"--stage-lineups"=>"PAC_STAGE_LINEUPS","--training-anchors"=>"PAC_TRAINING_ANCHORS","--anchor-band"=>"PAC_ANCHOR_BAND",_=>break};
        settings.push((var,value));
        args=&args[1..];
    }
    let (retain, args) =
        if let Some(spec) = args.first().and_then(|s| s.strip_prefix("--retained=")) {
            let (dir, slots) = spec
                .rsplit_once(',')
                .ok_or("invalid retained pool setting")?;
            (
                Some((
                    Path::new(dir),
                    slots.parse::<usize>().map_err(|e| e.to_string())?,
                )),
                &args[1..],
            )
        } else {
            (None, args)
        };
    let (worker, args) = args
        .split_first()
        .ok_or("worker-shard requires worker and arguments")?;
    let output = args
        .iter()
        .find_map(|a| a.strip_prefix("--output="))
        .ok_or("gradient shard missing output")?;
    let (ok, _, err) = invoke(
        Command::new(worker).arg("--supports").args(args),
        Duration::from_secs(20),
    )?;
    if ok != 0 {
        return Err(err);
    }
    let start = std::time::Instant::now();
    let stdout = if let Some((dir, lanes)) = retain {
        super::daemon::request(dir, lanes, worker, args, evaluation)?;
        if evaluation {
            String::new()
        } else {
            let reports: Value = serde_json::from_slice(
                &fs::read(Path::new(output).join("rl-training.json")).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            format!(
                "PAC_RL_UPDATE={}",
                reports.get(0).ok_or("missing retained shard report")?
            )
        }
    } else {
        let (code, stdout, stderr) = {
            let mut cmd = Command::new(worker);
            cmd.args(args);
            cmd.envs(settings);
            invoke(&mut cmd, Duration::from_secs(600))?
        };
        if code != 0 {
            return Err(format!("worker exited {code}: {stderr}{stdout}"));
        }
        stdout
    };
    let filename = if evaluation {
        if mode == "worker-search" {
            "spending-search.json"
        } else if mode == "worker-corpus" {
            "value-states.jsonl.gz"
        } else {
            "validation.json"
        }
    } else {
        let header = stdout
            .lines()
            .find(|s| s.starts_with("PAC_RL_UPDATE="))
            .ok_or("missing training receipt")?;
        println!("{header}");
        "rl-gradient.json"
    };
    println!(
        "PAC_RL_TIMING={}",
        json!({"elapsedMs":start.elapsed().as_secs_f64()*1000.})
    );
    let encoded = pack(&fs::read(Path::new(output).join(filename)).map_err(|e| e.to_string())?)?;
    for chunk in encoded.as_bytes().chunks(3500) {
        println!("PAC_GRADIENT_CHUNK={}", std::str::from_utf8(chunk).unwrap());
    }
    println!("PAC_GRADIENT_COMPLETE={}", encoded.len());
    Ok(())
}
pub struct Cloud {
    pub fleet: Arc<Fleet>,
    staging: PathBuf,
    prefix: String,
    control: String,
    ready: Mutex<HashSet<(String, String)>>,
    cache_misses: Mutex<HashSet<String>>,
    pub inline: bool,
    pub scp: bool,
    pub cache: bool,
    pub retained: bool,
    lanes: usize,
    daemon_directory: String,
    seen: Mutex<HashSet<String>>,
    timing_lanes: Mutex<HashMap<String, (usize, Vec<bool>)>>,
}
impl Cloud {
    pub fn open(
        config: Config,
        dir: &Path,
        count: usize,
        width: usize,
        start: WaveStart,
    ) -> Result<Self> {
        Self::start(config, dir, count, width, false, Some(start))
    }
    pub fn arena(config: Config, dir: &Path, count: usize, width: usize) -> Result<Self> {
        Self::research(config, dir, count, width, true)
    }
    pub fn research(
        config: Config,
        dir: &Path,
        count: usize,
        width: usize,
        keep: bool,
    ) -> Result<Self> {
        Self::start(config, dir, count, width, keep, None)
    }
    fn start(
        config: Config,
        dir: &Path,
        count: usize,
        width: usize,
        keep: bool,
        start: Option<WaveStart>,
    ) -> Result<Self> {
        let tag = format!(
            "pac-wave-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let stage = std::env::temp_dir().join(&tag);
        fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let binary = std::env::var_os("PAC_FLEET_LINUX_CONTROLLER")
            .map(PathBuf::from)
            .unwrap_or_else(|| config.root.join("sim-rs/fleet/dist/linux-x64/pac-fleet"));
        fs::copy(&binary, stage.join("pac-fleet"))
            .map_err(|e| format!("{}: {e}", binary.display()))?;
        let prefix = format!("/home/user/pac-fleet/{tag}");
        let control = format!("{prefix}/pac-fleet");
        let fleet = Fleet::open_for(config, stage.clone(), count, keep, width, start)?;
        let c = Self {
            fleet,
            staging: stage,
            prefix,
            control,
            ready: Mutex::default(),
            cache_misses: Mutex::default(),
            inline: false,
            scp: false,
            cache: false,
            retained: false,
            lanes: width,
            daemon_directory: format!("/tmp/{tag}-daemons"),
            seen: Mutex::default(),
            timing_lanes: Mutex::default(),
        };
        let _ = dir;
        Ok(c)
    }
    fn command(&self, id: &str, args: &[String], secs: u64, stream: bool) -> Result<String> {
        if let Some(sessions) = &self.fleet.streams {
            return sessions.command(&self.fleet.config.cli, id, args, secs);
        }
        let mut cmd = vec![
            "exec".into(),
            "--no-update".into(),
            "--timeout".into(),
            secs.to_string(),
            "--cwd".into(),
            "pac-fleet".into(),
        ];
        if stream {
            cmd.push("--stream".into())
        }
        cmd.extend([id.to_owned(), "--".into()]);
        cmd.extend_from_slice(args);
        let (code, stdout, stderr) = self.fleet.config.call(&cmd, secs + 40)?;
        if code != 0 {
            return Err(format!("Boat worker {id}: {stderr}{stdout}"));
        }
        if stream {
            let mut output = String::new();
            let mut success = None;
            for line in stdout.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    match v["type"].as_str() {
                        Some("stdout" | "stderr") => {
                            output.push_str(v["data"].as_str().unwrap_or(""))
                        }
                        Some("exit") => success = v["success"].as_bool(),
                        _ => (),
                    }
                }
            }
            if success != Some(true) {
                return Err(format!("incomplete remote command: {output}"));
            }
            Ok(output)
        } else {
            let frame: Value = serde_json::from_str(
                stdout
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .next_back()
                    .unwrap_or(""),
            )
            .map_err(|e| e.to_string())?;
            if frame["success"] != true {
                return Err(format!("Boat worker {id} rejected command: {frame}"));
            }
            Ok(frame["stdout"].as_str().unwrap_or("").to_owned())
        }
    }
    fn object(&self, id: &str, local: &Path) -> Result<String> {
        let hash = digest(local)?;
        let remote = if self.cache {
            format!("/home/user/pac-fleet/.pac-weight-objects/{hash}")
        } else {
            format!("{}/{hash}", self.prefix)
        };
        if (self.cache || self.inline)
            && self
                .ready
                .lock()
                .unwrap()
                .contains(&(id.to_string(), hash.clone()))
        {
            return Ok(remote);
        }
        let verify = vec![
            self.control.clone(),
            "verify-file".into(),
            remote.clone(),
            hash.clone(),
        ];
        if self.cache && self.command(id, &verify, 20, false).is_ok() {
            self.ready.lock().unwrap().insert((id.into(), hash));
            return Ok(remote);
        }
        let inline_data = if self.inline {
            let packed = pack(&fs::read(local).map_err(|e| e.to_string())?)?;
            // Bound the receive-file argv below Linux's exec limit. Large
            // weights still use the verified, atomic SCP publication path.
            (self.fleet.streams.is_none() || packed.len() <= 512 * 1024).then_some(packed)
        } else {
            None
        };
        if let Some(data) = inline_data {
            let mut cmd = vec![
                self.control.clone(),
                "receive-file".into(),
                remote.clone(),
                hash.clone(),
            ];
            cmd.extend(
                data.as_bytes()
                    .chunks(32000)
                    .map(|s| std::str::from_utf8(s).unwrap().into()),
            );
            self.command(id, &cmd, 120, false)?;
        } else {
            if self.cache {
                self.command(
                    id,
                    &[
                        "mkdir".into(),
                        "-p".into(),
                        "/home/user/pac-fleet/.pac-weight-objects".into(),
                    ],
                    20,
                    false,
                )?;
            }
            // Upload to a private path before publishing. Other shards can reference an existing verified object.
            let staging = format!(
                "{}/input-{}-{:?}.tmp",
                self.prefix,
                hash,
                std::thread::current().id()
            );
            // Boat's push only copies directories, so a single file always travels by scp.
            if self.scp || local.is_file() {
                self.fleet.config.ok(
                    &[
                        "scp",
                        "--no-update",
                        &local.to_string_lossy(),
                        &format!("{id}:{staging}"),
                    ],
                    120,
                )?;
            } else {
                self.fleet.config.ok(
                    &[
                        "push",
                        "--no-update",
                        "--to",
                        &staging,
                        id,
                        &local.to_string_lossy(),
                    ],
                    120,
                )?;
            }
            self.command(
                id,
                &[
                    self.control.clone(),
                    "publish-file".into(),
                    staging,
                    remote.clone(),
                    hash.clone(),
                ],
                30,
                false,
            )?;
            self.command(id, &verify, 20, false)?;
        }
        // receive-file verifies the digest and atomically writes the run-private file.
        if self.cache || self.inline {
            self.ready.lock().unwrap().insert((id.into(), hash));
        }
        Ok(remote)
    }
    // Check cache entries and run the worker in one round trip. A miss is
    // reported before worker execution, so filling the cache cannot replay a shard.
    fn cached_stream_shard(
        &self, id: &str, worker: &[String], pending: &[(PathBuf, String, String)],
    ) -> Result<String> {
        if pending.is_empty() {
            return self.command(id, worker, 560, true);
        }
        let include_weights = self.cache_misses.lock().unwrap().contains(id);
        let check = r#"control=$1; count=$2; shift 2
while [ "$count" -gt 0 ]; do
    if ! "$control" verify-file "$1" "$2" >/dev/null 2>&1; then
        if [ -z "$3" ]; then
            printf 'PAC_STREAM_CACHE_MISS\n'
            exit 0
        fi
        "$control" receive-file "$1" "$2" "$3" || exit 1
    fi
    shift 3
    count=$((count-1))
done
exec "$@""#;
        let mut command = vec![
            "sh".into(), "-c".into(), check.into(), "cached-shard".into(),
            self.control.clone(), pending.len().to_string(),
        ];
        let mut packed_size = 0;
        for (local, path, hash) in pending {
            // A live learner normally produces a new checkpoint at every update.
            // After the first miss on this VM, include small weights with the next
            // launch. Keep each shell argument and the entire argv below exec limits.
            let mut packed = String::new();
            if include_weights && fs::metadata(local).is_ok_and(|m| m.len() <= 512 * 1024) {
                let data = pack(&fs::read(local).map_err(|e| e.to_string())?)?;
                if data.len() <= 96 * 1024 && packed_size + data.len() <= 384 * 1024 {
                    packed_size += data.len();
                    packed = data;
                }
            }
            command.extend([path.clone(), hash.clone(), packed]);
        }
        command.extend_from_slice(worker);
        let output = self.command(id, &command, 560, true)?;
        if output == "PAC_STREAM_CACHE_MISS\n" {
            self.cache_misses.lock().unwrap().insert(id.to_owned());
            for (local, expected, _) in pending {
                if self.object(id, local)? != *expected {
                    return Err("checkpoint changed during shard dispatch".into());
                }
            }
            return self.command(id, worker, 560, true);
        }
        let mut ready = self.ready.lock().unwrap();
        for (_, _, hash) in pending { ready.insert((id.to_owned(), hash.clone())); }
        Ok(output)
    }
    pub fn run(&self, args: &[String], gradient: &Path) -> Result<String> {
        self.run_timed(args, gradient, false)
            .map(|(stdout, _)| stdout)
    }
    pub fn run_timed(
        &self,
        args: &[String],
        gradient: &Path,
        timing: bool,
    ) -> Result<(String, Option<Value>)> {
        for _ in 0..4 {
            let id = self.fleet.acquire(1200)?;
            let _live_lease = crate::live::lease(&id);
            let slot = if timing {
                let mut map = self.timing_lanes.lock().unwrap();
                let base = map.len() * self.lanes;
                let (start, busy) = map
                    .entry(id.clone())
                    .or_insert_with(|| (base, vec![false; self.lanes]));
                let i = busy
                    .iter()
                    .position(|x| !*x)
                    .expect("a fleet lease reserves one lane");
                busy[i] = true;
                Some(*start + i)
            } else {
                None
            };
            let started = Instant::now();
            let result = (|| {
                let corpus = gradient
                    .file_name()
                    .is_some_and(|p| p == "value-states.jsonl.gz");
                let search = gradient
                    .file_name()
                    .is_some_and(|p| p == "spending-search.json");
                let evaluation = corpus
                    || search
                    || gradient.file_name().is_some_and(|p| p == "validation.json");
                let mut remote = vec![
                    self.control.clone(),
                    if search {
                        "worker-search".into()
                    } else if corpus {
                        "worker-corpus".into()
                    } else if evaluation {
                        "worker-eval".into()
                    } else {
                        "worker-shard".into()
                    },
                    self.fleet.worker_path.clone(),
                ];
                if self.retained
                    && !search
                    && !args.iter().any(|a| a.starts_with("--fleet-"))
                {
                    self.seen.lock().unwrap().insert(id.clone());
                    remote.insert(
                        2,
                        format!("--retained={},{}", self.daemon_directory, self.lanes),
                    );
                }
                let mut pending = Vec::new();
                for arg in args {
                    if let Some(path)=arg.strip_prefix("--fleet-training-anchors="){
                        remote.insert(2,format!("--training-anchors={}",self.object(&id,Path::new(path))?));
                    }else if let Some(band)=arg.strip_prefix("--fleet-anchor-band="){remote.insert(2,format!("--anchor-band={band}"));}
                    else if let Some(path) = arg.strip_prefix("--fleet-stage-lineups=") {
                        remote.insert(
                            2,
                            format!("--stage-lineups={}", self.object(&id, Path::new(path))?),
                        );
                    } else if let Some((key, path)) = arg.split_once('=')
                        && matches!(
                            key,
                            "--rl-checkpoint"
                                | "--rl-sparring"
                                | "--opponent"
                                | "--rl-eval"
                                | "--rl-control"
                                | "--candidate"
                                | "--rl-foundation"
                                | "--spending-search"
                                | "--spending-book"
                                | "--rl-eval-option-residual-early"
                                | "--rl-eval-option-residual-late"
                                | "--rl-eval-craft-level-curve"
                        )
                    {
                        let remote_path = if self.fleet.streams.is_some() && self.cache {
                            let hash = digest(Path::new(path))?;
                            let target = format!("/home/user/pac-fleet/.pac-weight-objects/{hash}");
                            if !self.ready.lock().unwrap().contains(&(id.clone(), hash.clone()))
                                && !pending.iter().any(|(_, _, prev)| prev == &hash) {
                                pending.push((PathBuf::from(path), target.clone(), hash));
                            }
                            target
                        } else {
                            self.object(&id, Path::new(path))?
                        };
                        remote.push(format!("{key}={remote_path}"));
                    } else if arg.starts_with("--output=") {
                        let leaf = gradient
                            .parent()
                            .and_then(|p| p.file_name())
                            .ok_or("invalid shard path")?
                            .to_string_lossy();
                        remote.push(format!(
                            "--output={}/{leaf}-{:?}-{}",
                            self.prefix,
                            std::thread::current().id(),
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_nanos()
                        ));
                    } else {
                        remote.push(arg.clone());
                    }
                }
                let sent = Instant::now();
                let stdout = self.cached_stream_shard(&id, &remote, &pending)?;
                let elapsed = sent.elapsed();
                let timing = if let Some(slot) = slot {
                    let records = stdout
                        .lines()
                        .filter_map(|l| l.strip_prefix("PAC_RL_TIMING="))
                        .collect::<Vec<_>>();
                    let [record] = records.as_slice() else {
                        return Err("invalid validation timing records".into());
                    };
                    let data: Value = serde_json::from_str(record).map_err(|e| e.to_string())?;
                    let ms = data["elapsedMs"]
                        .as_f64()
                        .filter(|t| t.is_finite() && *t >= 0.)
                        .ok_or("invalid validation native timing")?;
                    Some(
                        json!({"slot":slot,"setupMs":sent.duration_since(started).as_millis(),"transportMs":elapsed.as_millis(),"nativeMs":ms.round() as u64}),
                    )
                } else {
                    None
                };
                let mut chunks = String::new();
                let mut sizes = vec![];
                for line in stdout.lines() {
                    if let Some(c) = line.strip_prefix("PAC_GRADIENT_CHUNK=") {
                        chunks.push_str(c);
                    }
                    if let Some(n) = line.strip_prefix("PAC_GRADIENT_COMPLETE=") {
                        sizes.push(n.parse::<usize>().map_err(|e| e.to_string())?);
                    }
                }
                if sizes != [chunks.len()] {
                    return Err("incomplete remote gradient".into());
                }
                let data = unpack(&chunks)?;
                if !corpus {
                    serde_json::from_slice::<Value>(&data).map_err(|e| e.to_string())?;
                }
                write_atomic(gradient, &data)?;
                write_atomic(&gradient.parent().unwrap().join("boat.txt"), b"complete\n")?;
                Ok((stdout, timing))
            })();
            if let Some(slot) = slot {
                let mut map = self.timing_lanes.lock().unwrap();
                let (base, busy) = map.get_mut(&id).unwrap();
                busy[slot - *base] = false;
            }
            match result {
                Ok(out) => {
                    self.fleet.release(&id);
                    return Ok(out);
                }
                Err(e) => self.fleet.retire(&id, e),
            }
        }
        Err("gradient shard failed on four workers".into())
    }
    pub fn publish(&self, dir: &Path) -> Result<()> {
        let info = self.fleet.info();
        let ids = info["machines"].as_array().unwrap();
        let workers = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (i.to_string(), id.clone()))
            .collect::<serde_json::Map<_, _>>();
        if !workers.is_empty() {
            write_atomic(
                &dir.join("active-boat.json"),
                json!({"directory":"pac-fleet","workers":workers})
                    .to_string()
                    .as_bytes(),
            )?;
        }
        Ok(())
    }
}
impl Drop for Cloud {
    fn drop(&mut self) {
        let seen = self.seen.lock().unwrap().clone();
        let ids: Vec<_> = seen.into_iter().collect();
        let cloud: &Cloud = self;
        let cleanup_concurrency = if self.fleet.streams.is_some() { ids.len().clamp(8, 32) } else { 8 };
        for group in ids.chunks(cleanup_concurrency) {
            std::thread::scope(|scope| {
                for id in group {
                    scope.spawn(move || {
                        if let Err(e) = cloud.command(id, &[
                            cloud.control.clone(), "stop-daemons".into(), cloud.daemon_directory.clone()
                        ], 30, false) {
                            eprintln!("cleanup retained worker {id}: {e}");
                        }
                    });
                }
            });
        }

        if let Err(e) = self.fleet.close() {
            eprintln!("fleet cleanup: {e}");
        }
        let _ = fs::remove_dir_all(&self.staging);
    }
}
