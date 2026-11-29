//! The bindings' summary path (`run_fights_json`, used by the Node addon and the ctypes library)
//! and the trace runner (`run_case`, used by bin/trace) must run the same engine code: compare
//! winner, ticks and unsupported features on the whole parity corpora.
use pac_sim::trace::{run_case, run_fights_json, FightCase};

fn check(file: &str) {
    let path = format!("{}/parity/data/{}", env!("CARGO_MANIFEST_DIR"), file);
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("skipping {} (not present)", path);
        return;
    };
    let lines: Vec<String> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| l.to_string()).collect();
    let summaries = run_fights_json(&lines, std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4), false);
    assert_eq!(summaries.len(), lines.len());
    for (line, s) in lines.iter().zip(summaries.iter()) {
        let fc: FightCase = serde_json::from_str(line).unwrap();
        let t = run_case(&fc);
        let outcome = match t.winner {
            "blue" => "win",
            "red" => "loss",
            _ => "draw",
        };
        assert_eq!(s.id, fc.id);
        assert!(s.error.is_none(), "{}: {:?}", fc.id, s.error);
        assert_eq!(s.outcome, outcome, "{} outcome", fc.id);
        assert_eq!(s.ticks, t.ticks, "{} ticks", fc.id);
        let tu: Vec<String> = t.unsupported.iter().map(|(f, _)| f.clone()).collect();
        assert_eq!(s.unsupported, tu, "{} unsupported", fc.id);
    }
}

#[test]
fn summary_path_matches_trace_runner_cases() {
    check("cases.jsonl");
}

#[test]
fn summary_path_matches_trace_runner_coverage() {
    check("coverage-cases.jsonl");
}
