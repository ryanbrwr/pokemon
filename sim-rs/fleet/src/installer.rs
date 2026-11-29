//! Install a content-addressed Rust trainer in an isolated namespace on retained workers.
use crate::{
    boat::{Config, training_slots},
    process::{Result, digest, write_atomic},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    if args.len() < 3 {
        return Err("install-workspace SOURCE_POOL OUTPUT NAMESPACE [--new-workers N] [--prepaid-cap DOLLARS] [--min-ready N]".into());
    }
    let namespace = &args[2];
    let suffix = namespace
        .strip_prefix("pac-")
        .ok_or("namespace must start with pac-")?;
    if suffix.is_empty()
        || !suffix
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        return Err("invalid namespace".into());
    }
    let mut new = 0usize;
    let mut prepaid = 0u64;
    let mut min_ready = 32usize;
    let mut i = 3;
    while i < args.len() {
        let (k, v) = args[i]
            .split_once('=')
            .map_or((args[i].as_str(), None), |(k, v)| (k, Some(v)));
        i += 1;
        if k == "--cache-native-templates" && v.is_none() {
            continue;
        }
        let value = if let Some(v) = v {
            v
        } else {
            let v = args.get(i).ok_or("missing installer argument")?;
            i += 1;
            v
        };
        match k {
            "--new-workers" => new = value.parse().map_err(|_| "invalid new worker count")?,
            "--min-ready" => min_ready = value.parse().map_err(|_| "invalid min-ready")?,
            "--prepaid-cap" => prepaid = crate::boat::prepaid_cents(value)?,
            _ => return Err(format!("unknown install option {k}")),
        }
    }
    if new > 30 || !(1..=300).contains(&min_ready) {
        return Err("invalid new-worker or minimum-ready count".into());
    }
    let prior: Value = serde_json::from_slice(&fs::read(&args[0]).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if prior["directory"] == *namespace {
        return Err("namespace must differ from the source pool".into());
    }
    let live = cfg.list(true)?;
    let entries = prior["workers"]
        .as_object()
        .ok_or("invalid source pool")?
        .iter()
        .filter_map(|(k, v)| v.as_str().filter(|id| live.contains(*id)).map(|id| (k, id)))
        .map(|(k, id)| {
            Ok((
                k.parse::<usize>().map_err(|_| "invalid worker index")?,
                id.to_string(),
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let out = Path::new(&args[1]);
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let temp = Temp(std::env::temp_dir().join(format!(
            "pac-install-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    let stage = temp.0.join(namespace);
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let dist = cfg.root.join("sim-rs/fleet/dist/linux-x64");
    let control = std::env::var_os("PAC_FLEET_LINUX_CONTROLLER")
        .map(PathBuf::from)
        .unwrap_or_else(|| dist.join("pac-fleet"));
    let train = std::env::var_os("PAC_FLEET_LINUX_TRAINER")
        .map(PathBuf::from)
        .unwrap_or_else(|| dist.join("pac-train"));
    let mut sums = String::new();
    for (name, path) in [
        ("pac-worker", &cfg.worker),
        ("pac-fleet", &control),
        ("pac-train", &train),
    ] {
        fs::copy(path, stage.join(name)).map_err(|e| format!("{}: {e}", path.display()))?;
        sums.push_str(&format!("{}  {name}\n", digest(path)?));
    }
    fs::write(stage.join("SHA256SUMS"), sums).map_err(|e| e.to_string())?;
    let verify = "set -eu; sha256sum -c SHA256SUMS >/dev/null; ./pac-worker --capabilities >/dev/null; echo PAC_BOAT_WARM_READY";
    let mut jobs = entries
        .into_iter()
        .map(|(idx, id)| (idx, Some(id)))
        .collect::<Vec<_>>();
    let first = jobs.last().map_or(0, |(i, _)| i + 1);
    if new > 0 {
        let info: Value =
            serde_json::from_str(&cfg.ok(&["limits", "--all", "--json", "--no-update"], 10)?)
                .map_err(|e| e.to_string())?;
        let (n, unit) = training_slots(&info, new as u64, prepaid);
        println!(
            "Starting {n} retained workers with a maximum prepaid reservation of {} cents.",
            n * unit
        );
        jobs.extend((0..n as usize).map(|i| (first + i, None)));
    }
    let next = AtomicUsize::new(0);
    let ready = Mutex::new(BTreeMap::<usize, String>::new());
    let errors = Mutex::new(vec![]);
    let stage = stage.to_str().ok_or("invalid workspace path")?;
    let dest = format!("/home/user/{namespace}");
    std::thread::scope(|scope| {
        for _ in 0..32.min(jobs.len()) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((slot, vm)) = jobs.get(i) else { break };
                    let result = (|| -> Result<String> {
                        if let Some(id) = vm {
                            cfg.ok(&["push", "--no-update", "--to", &dest, id, stage], 120)?;
                            let text = cfg.ok(
                                &[
                                    "exec",
                                    "--no-update",
                                    "--timeout",
                                    "25",
                                    "--cwd",
                                    namespace,
                                    id,
                                    "--",
                                    "sh",
                                    "-c",
                                    verify,
                                ],
                                35,
                            )?;
                            let frame: Value =
                                serde_json::from_str(&text).map_err(|e| e.to_string())?;
                            if frame["success"] != true
                                || !frame["stdout"]
                                    .as_str()
                                    .unwrap_or("")
                                    .contains("PAC_BOAT_WARM_READY")
                            {
                                return Err("trainer verification failed".into());
                            }
                            Ok(id.clone())
                        } else {
                            let text = cfg.ok(
                                &[
                                    "run",
                                    "--personal",
                                    "--no-env",
                                    "--type",
                                    "xlarge",
                                    "--timeout",
                                    "150",
                                    "--no-update",
                                    "--push",
                                    stage,
                                    "--keep",
                                    "--",
                                    "sh",
                                    "-c",
                                    verify,
                                ],
                                180,
                            )?;
                            if !text.contains("PAC_BOAT_WARM_READY") {
                                return Err("new trainer did not become ready".into());
                            }
                            text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                                .find(|s| s.starts_with("bx_") && s.len() > 3)
                                .map(String::from)
                                .ok_or("missing new worker ID".into())
                        }
                    })();
                    match result {
                        Ok(id) => {
                            ready.lock().unwrap().insert(*slot, id);
                        }
                        Err(e) => errors.lock().unwrap().push(e),
                    }
                }
            });
        }
    });
    let ready = ready.into_inner().unwrap();
    if ready.len() < min_ready {
        return Err(format!(
            "Only {} workers installed the trainer. {}",
            ready.len(),
            errors.into_inner().unwrap().join("; ")
        ));
    }
    let record = json!({"directory":namespace,"workers":ready});
    let mut text = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
    text.push(b'\n');
    write_atomic(&out.join("active-boat.json"), &text)?;
    println!(
        "{} workers are ready with a compiled Rust trainer.",
        ready.len()
    );
    Ok(())
}
