use pac_sim::policy::Policy;
use pac_sim::worker::batch_env::{
    eval_entity_net, eval_entity_net_gpu, rollout_entity_net, rollout_entity_net_gpu,
};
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

fn parse_gpu_servers(spec: &str) -> Vec<(PathBuf, PathBuf)> {
    spec.split(',')
        .filter(|s| !s.is_empty())
        .map(|entry| {
            let mut parts = entry.splitn(2, ':');
            let sock = PathBuf::from(parts.next().expect("missing sock path"));
            let shm = PathBuf::from(parts.next().expect("expected sock:shm pair"));
            (sock, shm)
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut mode = String::from("eval");
    let mut model_path = PathBuf::new();
    let mut gpu_servers_spec: Option<String> = None;
    let mut max_batch: usize = 512;
    let mut envs_per_thread: usize = 8;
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
    let mut step_penalty: f32 = 0.0;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => { i += 1; mode = args[i].clone(); }
            "--model" => { i += 1; model_path = PathBuf::from(&args[i]); }
            "--gpu-servers" => { i += 1; gpu_servers_spec = Some(args[i].clone()); }
            "--max-batch" => { i += 1; max_batch = args[i].parse().expect("invalid --max-batch"); }
            "--envs-per-thread" => { i += 1; envs_per_thread = args[i].parse().expect("invalid --envs-per-thread"); }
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
            "--step-penalty" => { i += 1; step_penalty = args[i].parse().expect("invalid --step-penalty"); }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let opp = load_policy(opponent_path.as_ref());
    let gpu_servers = gpu_servers_spec.as_deref().map(parse_gpu_servers);

    match mode.as_str() {
        "eval" => {
            let s = if let Some(srvs) = &gpu_servers {
                eval_entity_net_gpu(
                    srvs, max_batch, envs_per_thread, &opp, games, threads, seed, greedy,
                    temperature, max_moves,
                )
            } else {
                let net = Arc::new(EntityNet::load(&model_path).unwrap_or_else(|e| {
                    eprintln!("failed to load .pacnet {}: {e}", model_path.display());
                    std::process::exit(1);
                }));
                eval_entity_net(net, &opp, games, threads, seed, greedy, temperature, stateless, max_moves)
            }
            .unwrap_or_else(|e| {
                eprintln!("eval failed: {e}");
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
            let s = if let Some(srvs) = &gpu_servers {
                rollout_entity_net_gpu(
                    srvs, max_batch, envs_per_thread, &opp, games, threads, seed, all_seats,
                    temperature, max_moves, gamma, lam, shape_scale, step_penalty, &out_dir,
                )
            } else {
                let net = Arc::new(EntityNet::load(&model_path).unwrap_or_else(|e| {
                    eprintln!("failed to load .pacnet {}: {e}", model_path.display());
                    std::process::exit(1);
                }));
                rollout_entity_net(
                    net, &opp, games, threads, seed, all_seats, temperature, stateless, max_moves,
                    gamma, lam, shape_scale, step_penalty, &out_dir,
                )
            }
            .unwrap_or_else(|e| {
                eprintln!("rollout failed: {e}");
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
