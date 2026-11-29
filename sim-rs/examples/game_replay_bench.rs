//! Time engine replay on decompressed decision logs, with final fidelity checks.
use pac_sim::game::driver::{GameConfig, replay_with_trace};
use std::{fs::File, io::BufReader, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = GameConfig::default();
    let mut successes = 0;
    let mut count = 0;
    let started = Instant::now();
    for path in std::env::args().skip(1) {
        let file = BufReader::new(File::open(&path)?);
        let (matched, id, seed) =
            replay_with_trace(file, std::io::sink(), &path, &config, false)?;
        config.matter_next_id = id;
        config.matter_seed = seed;
        successes += usize::from(matched);
        count += 1;
    }
    println!("{successes}/{count} matched, {:.3}s elapsed", started.elapsed().as_secs_f64());
    if count == 0 || successes != count {
        std::process::exit(1);
    }
    Ok(())
}
