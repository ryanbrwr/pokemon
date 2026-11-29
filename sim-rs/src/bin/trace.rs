//! Runner: `trace <cases.jsonl> <out.jsonl> [--threads=N] [--filter=substring]`
//! Runs every case like parity/oracle.ts (one fight per thread at a time) and writes traces
//! in input order. Reports wall time and fights/second on stderr.
use pac_sim::trace::{run_case, FightCase};
use std::io::{BufRead, BufWriter, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if pos.len() < 2 {
        eprintln!("usage: trace <cases.jsonl> <out.jsonl> [--threads=N] [--filter=substr]");
        std::process::exit(2);
    }
    let opt = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{}=", k)).map(|s| s.to_string()));
    let threads: usize = opt("threads").and_then(|s| s.parse().ok()).unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4));
    let filter = opt("filter");
    let file = std::fs::File::open(pos[0]).expect("cases");
    let lines: Vec<String> = std::io::BufReader::new(file)
        .lines()
        .map(|l| l.unwrap())
        .filter(|l| !l.trim().is_empty())
        .filter(|l| filter.as_ref().map(|f| l.contains(f.as_str())).unwrap_or(true))
        .collect();
    let n = lines.len();
    pac_sim::data::data(); // load tables once
    let started = std::time::Instant::now();
    let lines = Arc::new(lines);
    let next = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(vec![None; n]));
    let mut handles = vec![];
    for _ in 0..threads.max(1) {
        let (lines, next, results) = (lines.clone(), next.clone(), results.clone());
        handles.push(
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= lines.len() {
                        break;
                    }
                    let fc: FightCase = match serde_json::from_str(&lines[i]) {
                        Ok(f) => f,
                        Err(e) => {
                            eprintln!("bad case line {}: {}", i, e);
                            continue;
                        }
                    };
                    let id = fc.id.clone();
                    let out = std::panic::catch_unwind(|| run_case(&fc));
                    let json = match out {
                        Ok(t) => t.json,
                        Err(_) => format!("{{\"id\":{},\"weather\":\"\",\"winner\":\"draw\",\"ticks\":0,\"names\":{{}},\"frames\":[],\"casts\":[],\"error\":\"rust panic\"}}", serde_json::to_string(&id).unwrap()),
                    };
                    results.lock().unwrap()[i] = Some(json);
                })
                .unwrap(),
        );
    }
    for h in handles {
        h.join().unwrap();
    }
    let secs = started.elapsed().as_secs_f64();
    let out = std::fs::File::create(pos[1]).expect("out");
    let mut w = BufWriter::new(out);
    for r in results.lock().unwrap().iter().flatten() {
        w.write_all(r.as_bytes()).unwrap();
        w.write_all(b"\n").unwrap();
    }
    w.flush().unwrap();
    eprintln!("traced {} fights in {:.2}s on {} threads ({:.1} fights/s, {:.1} fights/s/thread)", n, secs, threads, n as f64 / secs, n as f64 / secs / threads as f64);
}
