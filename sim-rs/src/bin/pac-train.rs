use pac_sim::training::{Learner, TrainOptions, train, write_checkpoint};
use serde_json::Value;
use std::{io::Read, path::Path};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--final-rank-holdout") => return pac_sim::worker::final_boards::rank(&args[1..]),
        Some("--final-board-sidecar") => return pac_sim::worker::final_boards::sidecar(&args[1..]),
        // pac-train --blank-rich OUTPUT.json [--unfactorized]: a blank version-6 checkpoint.
        Some("--blank-rich") => {
            let output = args.get(1).ok_or("usage: pac-train --blank-rich OUTPUT.json [--unfactorized]")?;
            let factorized = match args.get(2).map(String::as_str) {
                None => true,
                Some("--unfactorized") => false,
                Some(other) => return Err(format!("unknown option {other}")),
            };
            let doc = Learner::blank_rich_document(factorized);
            Learner::from_value(doc.clone())?;
            write_checkpoint(Path::new(output), &doc)?;
            println!("{{\"checkpointHash\":\"{}\"}}", pac_sim::training::checkpoint_digest(&doc)?);
            return Ok(());
        }
        _ => {}
    }
    let cli = match args.first().map(String::as_str) {
        Some("--finish-sweep") => Some(pac_sim::worker::finish_sweep::run(&args[1..])),
        Some("--board-calibration") => Some(pac_sim::training::board_calibration_cli(&args[1..])),
        Some("--fit-board-rating") => Some(pac_sim::training::board_rating_cli(&args[1..])),
        Some("--fit-craft-unit-policy") => Some(pac_sim::training::imitation_cli(&args[1..])),
        Some("--fit-clone") => Some(pac_sim::training::clone_cli(&args[1..])),
        Some("--fit-placement-critic") => Some(pac_sim::training::placement_fit_cli(&args[1..])),
        Some("--fit-spending-search") => Some(pac_sim::training::spending_fit_cli(&args[1..])),
        Some("--merge-gradients") => Some(pac_sim::training::merge_cli(&args[1..])),
        Some("--calibrate-readout") => Some(pac_sim::training::calibration_cli(&args[1..])),
        _ if args.iter().any(|a| a.starts_with("--rl-train-search=")) => {
            Some(pac_sim::training::search_cli(&args))
        }
        _ if args.iter().any(|a| a.starts_with("--initialize-")) => {
            Some(pac_sim::training::initialize_cli(&args))
        }
        _ => None,
    };
    if let Some(result) = cli {
        println!(
            "{}",
            String::from_utf8(pac_sim::training::js_json(&result?, false)?)
                .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if args.len() != 2 {
        return Err("usage: pac-train INPUT.json OUTPUT.json".into());
    }
    let mut raw = vec![];
    if args[0] == "-" {
        std::io::stdin()
            .read_to_end(&mut raw)
            .map_err(|e| e.to_string())?;
    } else {
        raw = std::fs::read(&args[0]).map_err(|e| e.to_string())?;
    }
    let mut data: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let model = Learner::from_value(data["model"].take())?;
    let episodes =
        serde_json::from_value::<Vec<_>>(data["episodes"].take()).map_err(|e| e.to_string())?;
    let default_capture = data.get("captureGradient").is_none();
    let mut opts: TrainOptions = serde_json::from_value(data).map_err(|e| e.to_string())?;
    if default_capture {
        opts.capture_gradient = true;
    }
    write_checkpoint(Path::new(&args[1]), &train(&model, &episodes, &opts)?)
}
