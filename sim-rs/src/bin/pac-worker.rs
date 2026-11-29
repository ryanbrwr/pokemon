//! Native worker entry point. The launcher probes an invocation before selecting this backend.
use pac_sim::training::{calibration_cli, initialize_cli, js_json, merge_cli, search_cli};
use serde_json::{Value, json};
use std::process::ExitCode;

// Games allocate many small, short-lived menus on every thread; glibc's per-thread arenas
// spent a third of worker CPU in malloc, heap trimming and page faults.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn mode(args: &[String]) -> Result<&'static str, String> {
    if args.first().is_some_and(|s|s=="--calibration-capture"){pac_sim::worker::calibration_capture::settings(args)?;return Ok("calibration-capture");}
    if args.first().is_some_and(|s|matches!(s.as_str(),"--benchmark-native=fork"|"--benchmark-native=warm"|"--benchmark-native=speed"|"--benchmark-native=profile")){return Ok("native-benchmark");}
    if args.iter().any(|s| {
        matches!(
            s.as_str(),
            "--shard-daemon" | "--validation-daemon" | "--evaluation-daemon"
        )
    }) {
        pac_sim::worker::daemon::Settings::parse(args)?;
        return Ok("daemon");
    }
    if args.iter().any(|s| s.starts_with("--rl-search=")) {
        pac_sim::worker::rollout_search::Settings::parse(args)?;
        return Ok("rollout-search");
    }
    if args.iter().any(|s| s.starts_with("--rl-eval=")) {
        pac_sim::worker::evaluation::Settings::parse(args)?;
        return Ok("evaluation");
    }
    if args.iter().any(|s| s.starts_with("--candidate=")) {
        pac_sim::worker::validation::Settings::parse(args)?;
        return Ok("craft");
    }
    if args.iter().any(|s| s.starts_with("--spending-search=")) {
        pac_sim::worker::spending::Search::parse(args)?;
        return Ok("spending-search");
    }
    if args.iter().any(|s| s.starts_with("--rl-train-search=")) {
        return Ok("train-search");
    }
    if args.iter().any(|s| s == "--rl") {
        pac_sim::worker::trainer::Settings::parse(args)?;
        return Ok("training");
    }
    if args.iter().all(|a| {
        pac_sim::worker::metrics::Options::default().argument(a) || matches!(
            a.as_str(),
            "--late" | "--frontier" | "--endgame" | "--refine"
        ) || a.split_once('=').is_some_and(|(k, _)| {
            [
                "--parent",
                "--opponent",
                "--seed",
                "--games",
                "--generations",
                "--anchor-pressure",
                "--validation-games",
                "--workers",
                "--output",
            ]
            .contains(&k)
        })
    }) {
        return Ok("league");
    }
    match args.first().map(String::as_str) {
        Some(flag)
            if flag.split_once('=').is_some_and(|(k, v)| {
                !v.is_empty()
                    && [
                        "critic",
                        "actor",
                        "entities",
                        "action-effects",
                        "preparation-history",
                        "factorized-actions",
                        "kind-options",
                        "move-intents",
                        "late-board-effects",
                        "preparation-revisit",
                        "stage20-town-economy",
                        "early-market",
                    ]
                    .iter()
                    .any(|kind| k == format!("--initialize-{kind}"))
            }) =>
        {
            Ok("initialize")
        }
        Some("--calibrate-readout") if args.len() >= 5 => Ok("calibrate-readout"),
        Some("--merge-gradients") if args.len() >= 5 => Ok("merge-gradients"),
        Some("--merge-gradients") => {
            Err("usage: pac-worker --merge-gradients BASE OUTPUT MIX GRADIENT... [options]".into())
        }
        _ => Err("these rollout arguments have not passed native worker acceptance".into()),
    }
}

fn print_json(value: &Value) -> Result<(), String> {
    let bytes = js_json(value, false)?;
    println!("{}", String::from_utf8(bytes).map_err(|e| e.to_string())?);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--capabilities") {
        return match print_json(
            &json!({"worker":"pac-worker","version":1,"modes":["calibration-capture","native-benchmark","merge-gradients","calibrate-readout","initialize","train-search","training","evaluation","craft","daemon","spending-search","rollout-search","league"]}),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let probe = args.first().is_some_and(|s| s == "--supports");
    let args = if probe { &args[1..] } else { &args };
    let selected = match mode(args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    if probe {
        return ExitCode::SUCCESS;
    }
    let result = run(selected, args);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(mode: &str, args: &[String]) -> Result<(), String> {
    use pac_sim::worker::{daemon, evaluation, spending, trainer, validation};
    let (prefix, value) = match mode {
        "calibration-capture" => return pac_sim::worker::calibration_capture::run(args),
        "native-benchmark" => ("",pac_sim::worker::bench::run(args)?),
        "league" => ("", pac_sim::worker::league::run(args)?),
        "daemon" => return daemon::run(daemon::Settings::parse(args)?),
        "training" => return trainer::run(trainer::Settings::parse(args)?),
        "craft" => ("", validation::run(args)?),
        "evaluation" => ("", evaluation::run(evaluation::Settings::parse(args)?)?),
        "merge-gradients" => ("", merge_cli(&args[1..])?),
        "initialize" => ("", initialize_cli(args)?),
        "calibrate-readout" => ("", calibration_cli(&args[1..])?),
        "train-search" => ("PAC_RL_SEARCH_UPDATE=", search_cli(args)?),
        "rollout-search" => (
            if args.iter().any(|s| s.strip_prefix("--search-preparation-plans=").is_some_and(|v|v!="0")) {"PAC_RL_PREPARATION_PLANS="} else {"PAC_RL_SEARCH="},
            pac_sim::worker::rollout_search::run(args)?,
        ),
        "spending-search" => (
            "PAC_SPENDING_SEARCH=",
            spending::search(spending::Search::parse(args)?)?,
        ),
        _ => return Err(format!("unknown worker mode {mode}")),
    };
    print!("{prefix}");
    print_json(&value)
}
