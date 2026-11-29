//! Measure native full-match throughput and warm-heap process branching.
use crate::training::{checkpoint_digest, js_json};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Self, String> {
        let p = std::env::temp_dir().join(format!(
            "pac-bench-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos()
        ));
        fs::create_dir(&p).map_err(|e| e.to_string())?;
        Ok(Self(p))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn usage() -> Result<f64, String> {
    let mut u = std::mem::MaybeUninit::<libc::rusage>::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, u.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let u = unsafe { u.assume_init() };
    Ok((u.ru_utime.tv_sec + u.ru_stime.tv_sec) as f64
        + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) as f64 * 1e-6)
}
fn draw(seed: &mut f64) -> f64 {
    *seed = ((*seed * 1103515245. + 12345.) as u64 & 0x7fffffff) as f64;
    *seed / 2147483647.
}
fn branch(
    heap: &[f64],
    mut seed: f64,
    iterations: usize,
    dir: &Path,
    index: usize,
) -> Result<(), String> {
    let mut total = 0.;
    for i in 0..iterations {
        total += draw(&mut seed) * heap[i % heap.len()];
    }
    for _ in 0..50 {
        let allocated = (0..100000u32).collect::<Vec<_>>();
        total += std::hint::black_box(allocated).len() as f64;
    }
    let value = json!({"branch":index,"total":total,"next":draw(&mut seed)});
    fs::write(dir.join(index.to_string()), js_json(&value, false)?).map_err(|e| e.to_string())
}
fn fork_probe(branches: usize, iterations: usize) -> Result<Value, String> {
    let dir = Temp::new()?;
    let heap = (0..200000)
        .map(|i| crate::js::sin(i as f64))
        .collect::<Vec<_>>();
    let mut seed = 12345.;
    for _ in 0..1000 {
        draw(&mut seed);
    }
    let start = Instant::now();
    let mut children = Vec::with_capacity(branches);
    let mut failure = None;
    // This subcommand forks before initializing any pool, sockets or simulator threads.
    for i in 0..branches {
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            failure = Some(std::io::Error::last_os_error().to_string());
            break;
        }
        if pid == 0 {
            let result = branch(&heap, seed, iterations, &dir.0, i);
            unsafe { libc::_exit(i32::from(result.is_err())) };
        }
        children.push(pid);
    }
    for pid in children {
        let mut status = 0;
        loop {
            let n = unsafe { libc::waitpid(pid, &mut status, 0) };
            if n == pid {
                if !libc::WIFEXITED(status) || libc::WEXITSTATUS(status) != 0 {
                    failure = Some(format!("fork probe branch {pid} failed"));
                }
                break;
            }
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                failure = Some(e.to_string());
                break;
            }
        }
    }
    if let Some(e) = failure {
        return Err(e);
    }
    let mut result = None;
    for i in 0..branches {
        let v: Value = serde_json::from_slice(
            &fs::read(dir.0.join(i.to_string())).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let r = (v["total"].as_f64(), v["next"].as_f64());
        if v["branch"] != i || r.0.is_none() || r.1.is_none() || result.is_some_and(|p| p != r) {
            return Err("forked branches diverged".into());
        }
        result = Some(r);
    }
    Ok(
        json!({"backend":"rust","branches":branches,"identical":true,"ms":start.elapsed().as_millis()}),
    )
}
pub fn run(args: &[String]) -> Result<Value, String> {
    let mode = args[0]
        .strip_prefix("--benchmark-native=")
        .ok_or("missing native benchmark mode")?;
    let read = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{k}=")));
    let count = |k: &str, default: usize| {
        read(k)
            .map(str::parse::<usize>)
            .transpose()
            .map_err(|_| format!("invalid {k}"))
            .map(|n| n.unwrap_or(default))
    };
    if mode == "fork" {
        let branches = count("branches", 16)?;
        let iterations = count("iterations", 30_000_000)?;
        if !(1..=64).contains(&branches) || iterations == 0 {
            return Err("invalid fork workload".into());
        }
        return fork_probe(branches, iterations);
    }
    if !matches!(mode, "speed" | "warm" | "profile") {
        return Err(format!("unknown native benchmark mode {mode}"));
    }
    let dir = Temp::new()?;
    let policy = read("candidate").unwrap_or("full-match/benchmark/practice-policy.json");
    let opponent = read("opponent").unwrap_or(policy);
    let seed = read("seed").unwrap_or(if mode == "warm" {
        "1890000001"
    } else {
        "1900000001"
    });
    let workers = count("workers", 16)?;
    let base = count("validation-games", if mode == "profile" { 16 } else { 64 })?;
    let requested = read("validation-games").is_some();
    let arms = match mode {
        "profile" => vec![("profile", base, workers)],
        "speed" => vec![
            ("serial", base, 1),
            ("parallel", base, workers),
            ("larger", if requested { base } else { 128 }, workers),
        ],
        _ => vec![
            ("cold", base, workers),
            ("warm-first", base, workers),
            ("warm", base, workers),
        ],
    };
    let mut records = vec![];
    let mut first = None;
    for (label, n, workers) in arms {
        let mut validation = vec![
            format!("--candidate={policy}"),
            format!("--opponent={opponent}"),
            format!("--seed={seed}"),
            format!("--workers={workers}"),
            format!("--validation-games={n}"),
            format!("--output={}", dir.0.display()),
        ];
        for a in &args[1..] {
            if ![
                "--candidate=",
                "--opponent=",
                "--seed=",
                "--workers=",
                "--validation-games=",
                "--output=",
            ]
            .iter()
            .any(|k| a.starts_with(k))
            {
                validation.push(a.clone());
            }
        }
        let start = Instant::now();
        let cpu = usage()?;
        super::validation::run(&validation)?;
        let elapsed = start.elapsed();
        let cpu = usage()? - cpu;
        let report: Value = serde_json::from_slice(
            &fs::read(dir.0.join("validation.json")).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let orders = report["validation"][0]["results"]
            .as_array()
            .ok_or("benchmark produced no results")?
            .iter()
            .map(|r| json!([r["seed"], r["order"]]))
            .collect::<Vec<_>>();
        if orders.len() != n {
            return Err("incomplete benchmark".into());
        }
        let digest = checkpoint_digest(&json!(orders))?;
        let same = first
            .as_ref()
            .is_none_or(|expected: &Vec<Value>| orders.iter().zip(expected).all(|(a, b)| a == b));
        if !same {
            return Err(format!("{label} changed matched placements"));
        }
        if first.is_none() {
            first = Some(orders);
        }
        records.push(json!({"arm":label,"games":n,"workers":workers,"elapsedMs":elapsed.as_millis(),"cpuSeconds":cpu,"gamesPerSecond":n as f64/elapsed.as_secs_f64(),"placementsSha256":digest,"matched":same}));
    }
    Ok(json!({"backend":"rust","benchmark":mode,"runs":records}))
}
