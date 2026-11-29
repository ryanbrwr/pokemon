//! Unix socket protocol used by retained fleet gradient and evaluation workers.
use serde_json::json;
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Gradient,
    Validation,
    Evaluation,
}
pub struct Settings {
    mode: Mode,
    socket: PathBuf,
    workers: usize,
}
impl Settings {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut mode = None;
        let mut socket = None;
        let mut workers = None;
        for a in args {
            match a.as_str() {
                "--shard-daemon" | "--validation-daemon" | "--evaluation-daemon"
                    if mode.is_none() =>
                {
                    mode = Some(match a.as_str() {
                        "--shard-daemon" => Mode::Gradient,
                        "--validation-daemon" => Mode::Validation,
                        _ => Mode::Evaluation,
                    })
                }
                s if s.starts_with("--shard-socket=") => socket = Some(PathBuf::from(&s[15..])),
                s if s.starts_with("--workers=") => {
                    workers = Some(s[10..].parse().map_err(|_| "invalid worker count")?)
                }
                _ => return Err(format!("invalid daemon argument {a}")),
            }
        }
        let socket = socket
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("missing shard socket")?;
        let workers = workers
            .filter(|v| (1..=24).contains(v))
            .ok_or("invalid worker count")?;
        Ok(Self {
            mode: mode.ok_or("missing daemon mode")?,
            socket,
            workers,
        })
    }
}
fn request(
    mut stream: UnixStream,
    mode: Mode,
    workers: usize,
    busy: Arc<AtomicBool>,
    served: Arc<AtomicUsize>,
) {
    let start = Instant::now();
    let result = (|| {
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .map_err(|e| e.to_string())?;
        let mut body = Vec::new();
        (&mut stream)
            .take(64001)
            .read_to_end(&mut body)
            .map_err(|e| e.to_string())?;
        if body.len() > 64000 {
            return Err("oversized shard request".into());
        }
        let args: Vec<String> = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        if !args.contains(&format!("--workers={workers}"))
            || !args.iter().any(|s| s.starts_with("--output="))
        {
            return Err("shard worker count or output path differs from daemon request".into());
        }
        if busy.swap(true, Ordering::AcqRel) {
            return Err("workers already serving a shard".into());
        }
        struct Release(Arc<AtomicBool>);
        impl Drop for Release {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release)
            }
        }
        let _release = Release(busy);
        let r = match mode {
            Mode::Gradient
                if [
                    "--rl",
                    "--rl-full-actions",
                    "--rl-gradient-only",
                    "--rl-worker-gradients",
                    "--generations=1",
                ]
                .iter()
                .all(|flag| args.iter().any(|s| s == flag)) =>
            {
                super::trainer::run(super::trainer::Settings::parse(&args)?)
            }
            Mode::Validation | Mode::Evaluation
                if args.iter().any(|s| s.starts_with("--rl-eval=")) =>
            {
                super::evaluation::run(super::evaluation::Settings::parse(&args)?).map(|_| ())
            }
            Mode::Evaluation if args.iter().any(|s| s.starts_with("--candidate=")) => {
                super::validation::run(&args).map(|_| ())
            }
            _ => Err("unsupported retained shard request".into()),
        };
        served.fetch_add(1, Ordering::Relaxed);
        r
    })();
    let reply = match result {
        Ok(()) => json!({"success":true,"elapsedMs":start.elapsed().as_millis()}),
        Err(error) => json!({"success":false,"error":error}),
    };
    let _ = stream.write_all(reply.to_string().as_bytes());
}
pub fn run(s: Settings) -> Result<(), String> {
    if let Ok(metadata) = fs::symlink_metadata(&s.socket) {
        if !metadata.file_type().is_socket() {
            return Err(format!("existing non-socket path {}", s.socket.display()));
        }
        match UnixStream::connect(&s.socket) {
            Ok(_) => return Err("a shard daemon is already listening".into()),
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                fs::remove_file(&s.socket).map_err(|e| e.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let listener = UnixListener::bind(&s.socket).map_err(|e| e.to_string())?;
    fs::set_permissions(&s.socket, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    let busy = Arc::new(AtomicBool::new(false));
    let served = Arc::new(AtomicUsize::new(0));
    listener
        .set_nonblocking(s.mode == Mode::Evaluation)
        .map_err(|e| e.to_string())?;
    let mut last = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                last = Instant::now();
                let busy = busy.clone();
                let served = served.clone();
                let workers = s.workers;
                let mode = s.mode;
                std::thread::spawn(move || request(stream, mode, workers, busy, served));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if busy.load(Ordering::Acquire) {
                    last = Instant::now();
                } else if served.load(Ordering::Relaxed) >= 12
                    || last.elapsed() >= Duration::from_secs(120)
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    fs::remove_file(&s.socket).map_err(|e| e.to_string())
}
