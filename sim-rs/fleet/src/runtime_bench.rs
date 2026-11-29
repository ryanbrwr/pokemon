//! Boat entry points for native CPU, throughput and warmed-fork measurements.
use super::{boat::Config, process::Result, search_pilot::Staging};
use std::fs;

pub fn run(config: &Config, op: &str, args: &[String]) -> Result<()> {
    let (mode, limit) = match op {
        "boat-profile" => ("profile", 1000),
        "boat-speed" => ("speed", 1600),
        "boat-bench-warm" => ("warm", 1500),
        "boat-fork-probe" => ("fork", 300),
        _ => return Err(format!("unknown runtime benchmark {op}")),
    };
    let policy = config
        .root
        .join("full-match/benchmark/practice-policy.json");
    let mut files = vec![(&config.worker, "pac-worker".into())];
    if mode != "fork" {
        files.push((&policy, "craft.json".into()));
    }
    let stage = Staging::with_files(files)?;
    let mut job = String::from("set -eu\nchmod +x ./pac-worker\n");
    if mode == "fork" {
        job.push_str("./pac-worker --benchmark-native=fork \"$@\"\n");
        let node = include_str!("../../../full-match/node-fork-probe.sh");
        let flags = r#"for flags in "--single-threaded" "--single-threaded --jitless" ""; do
  rm -f branch-*.json
  echo "FLAGS [$flags]"
  node $flags probe.cjs 2>&1 | tail -12 || true
done"#;
        job.push_str(&node.replace("node --single-threaded probe.cjs", flags));
    } else {
        let worker = format!(
            "./pac-worker --benchmark-native={mode} --candidate=craft.json --opponent=craft.json \"$@\""
        );
        if mode == "profile" {
            job.push_str(&format!("if command -v perf >/dev/null && perf stat -e task-clock true >/dev/null 2>&1; then\n  perf record -e task-clock -F 99 --call-graph dwarf -o native.perf -- {worker}\n  perf report --stdio --no-children --percent-limit 1 -i native.perf\nelse\n  {worker}\nfi\n"));
        } else {
            job.push_str(&worker);
        }
    }
    fs::write(stage.0.join("job.sh"), job).map_err(|e| e.to_string())?;
    let mut cli = [
        "run",
        "--personal",
        "--no-env",
        "--type",
        "xlarge",
        "--timeout",
    ]
    .map(String::from)
    .to_vec();
    cli.extend([
        limit.to_string(),
        "--no-update".into(),
        "--push".into(),
        stage.0.display().to_string(),
        "--".into(),
        "sh".into(),
        "job.sh".into(),
    ]);
    cli.extend_from_slice(args);
    let (status, stdout, stderr) = config.call(&cli, limit + 90)?;
    print!("{stdout}");
    eprint!("{stderr}");
    if status != 0 {
        return Err(format!("Boat {op} exited {status}"));
    }
    if mode == "warm" {
        let log = config
            .root
            .join(".full-build/experiments/bench-warm-rust.log");
        fs::create_dir_all(log.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(log, stdout).map_err(|e| e.to_string())?;
    }
    Ok(())
}
