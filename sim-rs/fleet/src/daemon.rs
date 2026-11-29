//! Request lifecycle for a daemon owned by a single fleet session and lane.
use super::process::{Result, invoke, write_atomic};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub fn request(
    directory: &Path,
    lanes: usize,
    worker: &str,
    args: &[String],
    evaluation: bool,
) -> Result<()> {
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let (lane, _owner) = loop {
        let mut available = None;
        for i in 0..lanes {
            let f = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join(format!("lane-{i}.lock")))
                .map_err(|e| e.to_string())?;
            if f.try_lock().is_ok() {
                available = Some((i, f));
                break;
            }
        }
        if let Some(lane) = available {
            break lane;
        }
        if Instant::now() > deadline {
            return Err("timed out acquiring retained worker lane".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let mode = if evaluation { "evaluation" } else { "shard" };
    let key = format!("{mode}-{lane}");
    let socket = directory.join(format!("{key}.sock"));
    let workers = args
        .iter()
        .find(|a| a.starts_with("--workers="))
        .cloned()
        .unwrap_or("--workers=1".into());
    let identity = format!("{worker}\n{workers}");
    let fingerprint = directory.join(format!("{key}.version"));
    if fs::read_to_string(&fingerprint).ok().as_deref() != Some(&identity) {
        stop(directory, &key)?;
    }
    let mut socket_stream = match UnixStream::connect(&socket) {
        Ok(stream) => stream,
        Err(_) => {
            let _ = fs::remove_file(&socket);
            let daemon_flag = format!("--{mode}-daemon");
            let socket_arg = format!("--shard-socket={}", socket.display());
            let (rc, _, err) = invoke(
                Command::new(worker).args(["--supports", &daemon_flag, &socket_arg, &workers]),
                Duration::from_secs(20),
            )?;
            if rc != 0 {
                return Err(format!("pac-worker retained mode unavailable: {err}"));
            }
            let out = fs::File::create(directory.join(format!("{key}.log")))
                .map_err(|e| e.to_string())?;
            let mut process = Command::new(worker)
                .args([daemon_flag, socket_arg, workers])
                .stdin(Stdio::null())
                .stdout(out.try_clone().map_err(|e| e.to_string())?)
                .stderr(out)
                .spawn()
                .map_err(|e| e.to_string())?;
            write_atomic(
                &directory.join(format!("{key}.pid")),
                process.id().to_string().as_bytes(),
            )?;
            write_atomic(&fingerprint, identity.as_bytes())?;
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if let Ok(stream) = UnixStream::connect(&socket) {
                    break stream;
                }
                if process.try_wait().map_err(|e| e.to_string())?.is_some()
                    || Instant::now() > deadline
                {
                    let _ = process.kill();
                    return Err("retained worker did not open its socket".into());
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    };
    socket_stream
        .set_read_timeout(Some(Duration::from_secs(560)))
        .map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut socket_stream, args).map_err(|e| e.to_string())?;
    socket_stream.flush().map_err(|e| e.to_string())?;
    socket_stream
        .shutdown(Shutdown::Write)
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![];
    socket_stream
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let frame: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if frame["success"] == true {
        Ok(())
    } else {
        Err(format!("retained worker failed: {}", frame["error"]))
    }
}
fn stop(directory: &Path, key: &str) -> Result<()> {
    let pidfile = directory.join(format!("{key}.pid"));
    let sock = directory.join(format!("{key}.sock"));
    if let Ok(text) = fs::read_to_string(&pidfile) {
        let pid: u32 = text.trim().parse().map_err(|_| "invalid worker pid")?;
        let flag = format!("--shard-socket={}", sock.display());
        let is_ours = if cfg!(target_os = "linux") {
            fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|cmdline| cmdline.split(|b| *b == 0).any(|p| p == flag.as_bytes()))
        } else {
            let (code, command, _) = invoke(
                Command::new("ps").args(["-p", &pid.to_string(), "-o", "command="]),
                Duration::from_secs(3),
            )?;
            code == 0 && command.split_whitespace().any(|arg| arg == flag)
        };
        if is_ours {
            let (code, _, err) = invoke(
                Command::new("kill").arg(pid.to_string()),
                Duration::from_secs(3),
            )?;
            if code != 0 && Path::new(&format!("/proc/{pid}")).exists() {
                return Err(err);
            }
        }
    }
    for suffix in ["pid", "sock", "version"] {
        let _ = fs::remove_file(directory.join(format!("{key}.{suffix}")));
    }
    Ok(())
}
pub fn stop_all(dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.extension().is_some_and(|s| s == "pid") {
            let k = p
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("invalid pid filename")?;
            stop(dir, k)?;
        }
    }
    Ok(())
}
