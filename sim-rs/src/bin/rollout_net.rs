use pac_sim::policy::Policy;
use pac_sim::worker::batch_env::{eval_entity_net, rollout_entity_net};
use pac_sim::worker::entity_net::EntityNet;
use std::path::PathBuf;
use std::sync::Arc;

fn load_policy(path: Option<&PathBuf>) -> Policy {
    match path {
        Some(p) => {
            let text = std::fs::read_to_string(p)
                .unwrap_or_else(|e| panic!("failed to read policy {}: {e}", p.display()));
            let val: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("failed to parse JSON {}: {e}", p.display()));
            Policy::from_value(&val)
                .unwrap_or_else(|e| panic!("failed to load policy {}: {e}", p.display()))
        }
        None => Policy::default(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut mode = String::from("eval");
    let mut model_path = PathBuf::new();
    let mut opponent_path: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from(".full-build/rl-shard");
    let mut games: usize = 128;
    let mut threads: usize = std::thread::available_parallelism()
        .map(|n| n.get().min(32))
        .unwrap_or(8);
    let mut seed: i64 = 910_001;
    let mut greedy = false;
    let mut temperature: f32 = 0.7;
    let mut stateless = false;
    let mut all_seats = false;
    let mut max_moves: i32 = 4;
    let mut gamma: f32 = 0.999;
    let mut lam: f32 = 0.95;
    let mut shape_scale: f32 = 1.0;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => { i += 1; mode = args[i].clone(); }
            "--model" => { i += 1; model_path = PathBuf::from(&args[i]); }
            "--opponent" => { i += 1; opponent_path = Some(PathBuf::from(&args[i])); }
            "--out" => { i += 1; out_dir = PathBuf::from(&args[i]); }
            "--games" => { i += 1; games = args[i].parse().expect("invalid --games"); }
            "--threads" => { i += 1; threads = args[i].parse().expect("invalid --threads"); }
            "--seed" => { i += 1; seed = args[i].parse().expect("invalid --seed"); }
            "--greedy" => { greedy = true; }
            "--temperature" => { i += 1; temperature = args[i].parse().expect("invalid --temperature"); }
            "--stateless" => { stateless = true; }
            "--all-seats" => { all_seats = true; }
            "--max-moves-per-stage" => { i += 1; max_moves = args[i].parse().expect("invalid --max-moves-per-stage"); }
            "--gamma" => { i += 1; gamma = args[i].parse().expect("invalid --gamma"); }
            "--gae-lambda" => { i += 1; lam = args[i].parse().expect("invalid --gae-lambda"); }
            "--shape-scale" => { i += 1; shape_scale = args[i].parse().expect("invalid --shape-scale"); }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let net = Arc::new(EntityNet::load(&model_path).unwrap_or_else(|e| {
        eprintln!("failed to load .pacnet {}: {e}", model_path.display());
        std::process::exit(1);
    }));
    let opp = load_policy(opponent_path.as_ref());

    match mode.as_str() {
        "eval" => {
            let s = eval_entity_net(
                net,
                &opp,
                games,
                threads,
                seed,
                greedy,
                temperature,
                stateless,
                max_moves,
            )
            .unwrap_or_else(|e| {
                eprintln!("eval_entity_net failed: {e}");
                std::process::exit(1);
            });
            println!(
                "RUST_EVAL games={} decisions={} sec={:.2} games_per_sec={:.2} dec_per_sec={:.0} mean_place={:.2} pairwise_wr={:.1}% top4={:.1}% first={:.1}%",
                s.games,
                s.decisions,
                s.elapsed_secs,
                s.games as f64 / s.elapsed_secs.max(1e-6),
                s.decisions as f64 / s.elapsed_secs.max(1e-6),
                s.mean_place,
                s.pairwise_winrate * 100.0,
                s.top4_rate * 100.0,
                s.first_rate * 100.0,
            );
        }
        "rollout" => {
            let s = rollout_entity_net(
                net,
                &opp,
                games,
                threads,
                seed,
                all_seats,
                temperature,
                stateless,
                max_moves,
                gamma,
                lam,
                shape_scale,
                &out_dir,
            )
            .unwrap_or_else(|e| {
                eprintln!("rollout_entity_net failed: {e}");
                std::process::exit(1);
            });
            let mb = s.total_bytes as f64 / (1024.0 * 1024.0);
            println!(
                "RUST_ROLLOUT episodes={} lobbies={} decisions={} sec={:.2} ep_per_sec={:.2} dec_per_sec={:.0} mean_place={:.2} pairwise_wr={:.1}% mb={:.1}",
                s.episodes,
                s.lobbies,
                s.decisions,
                s.elapsed_secs,
                s.episodes as f64 / s.elapsed_secs.max(1e-6),
                s.decisions as f64 / s.elapsed_secs.max(1e-6),
                s.mean_placement,
                (8.0 - s.mean_placement) / 7.0 * 100.0,
                mb,
            );
        }
        other => {
            eprintln!("Unknown --mode {other} (expected eval or rollout)");
            std::process::exit(2);
        }
    }
}
