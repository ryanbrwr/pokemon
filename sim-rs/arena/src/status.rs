//! Read the compact, atomically published arena receipts without contacting workers.
use crate::experiment::home;
use pac_fleet::{boat::Config, process::Result};
use std::{fs, time::SystemTime};

pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    let [name] = args else {
        return Err("usage: pac-arena status EXPERIMENT".into());
    };
    let dir = home(cfg).join("arena").join(name);
    let mut games = 0u64;
    let mut shards = 0;
    let mut recent_games = 0;
    let mut latest = None;
    let now = SystemTime::now();
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    for arm in fs::read_dir(&dir).map_err(io)? {
        let arm = arm.map_err(io)?;
        if arm.file_name().to_string_lossy().starts_with('.')
            || !arm.file_type().map_err(io)?.is_dir()
        {
            continue;
        }
        for receipt in fs::read_dir(arm.path()).map_err(io)? {
            let receipt = receipt.map_err(io)?;
            let filename = receipt.file_name();
            let Some((seed, count)) = filename
                .to_str()
                .and_then(|f| f.strip_suffix(".json"))
                .and_then(|f| f.split_once('-'))
            else {
                continue;
            };
            let (Ok(_), Ok(count)) = (seed.parse::<u64>(), count.parse::<u64>()) else {
                continue;
            };
            let modified = receipt.metadata().map_err(io)?.modified().map_err(io)?;
            let age = now.duration_since(modified).unwrap_or_default().as_secs();
            games += count;
            shards += 1;
            if age < 60 {
                recent_games += count;
            }
            latest = Some(latest.map_or(age, |previous: u64| previous.min(age)));
        }
    }
    let last = latest.map_or_else(|| "none yet".into(), |s| format!("{s}s ago"));
    println!(
        "{name} | {games} games recorded in {shards} shards | {:.1} games/s recorded over last 60s | latest receipt {last}",
        recent_games as f64 / 60.
    );
    Ok(())
}
