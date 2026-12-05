use pac_sim::policy::Policy;
use pac_sim::worker::batch_env::{
    eval_entity_net, eval_entity_net_gpu, eval_holdout_boards, load_training_boards,
    rollout_entity_net, rollout_entity_net_gpu,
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
    let mut opponent_pacnet_path: Option<PathBuf> = None;
    let mut opp_temperature: f32 = 0.5;
    let mut holdout_boards_path = PathBuf::from("full-match/benchmark/recorded-ranked-winners-256.json");
    let mut holdout_bouts: usize = 8;
    let mut holdout_games_path: Option<PathBuf> = None;
    let mut elite_boards_path: Option<PathBuf> = None;
    let mut elite_board_bonus: f32 = 0.0;
    let mut board_quality_bonus: f32 = 0.0;
    let mut out_dir = PathBuf::from(".full-build/rl-shard");
    let mut games: usize = 128;
    let mut threads: usize = std::thread::available_parallelism()
        .map(|n| n.get().min(32))
        .unwrap_or(8);
    let mut seed: i64 = 910_001;
    let mut targets_path: Option<PathBuf> = None;
    let mut target_offset: usize = 0;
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
            "--opponent-pacnet" => { i += 1; opponent_pacnet_path = Some(PathBuf::from(&args[i])); }
            "--opp-temperature" => { i += 1; opp_temperature = args[i].parse().expect("invalid --opp-temperature"); }
            "--holdout-boards" => { i += 1; holdout_boards_path = PathBuf::from(&args[i]); }
            "--holdout-games" => { i += 1; holdout_games_path = Some(PathBuf::from(&args[i])); }
            "--holdout-bouts" => { i += 1; holdout_bouts = args[i].parse().expect("invalid --holdout-bouts"); }
            "--elite-boards" => { i += 1; elite_boards_path = Some(PathBuf::from(&args[i])); }
            "--board-quality-bonus" => { i += 1; board_quality_bonus = args[i].parse().expect("invalid --board-quality-bonus"); }
            "--elite-board-bonus" => { i += 1; elite_board_bonus = args[i].parse().expect("invalid --elite-board-bonus"); }
            "--out" => { i += 1; out_dir = PathBuf::from(&args[i]); }
            "--targets" => { i += 1; targets_path = Some(PathBuf::from(&args[i])); }
            "--target-offset" => { i += 1; target_offset = args[i].parse().expect("invalid --target-offset"); }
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
    let opp_net = opponent_pacnet_path.as_ref().map(|p| {
        Arc::new(EntityNet::load(p).unwrap_or_else(|e| {
            eprintln!("failed to load --opponent-pacnet {}: {e}", p.display());
            std::process::exit(1);
        }))
    });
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
                eval_entity_net(
                    net, &opp, opp_net, opp_temperature, games, threads, seed, greedy, temperature,
                    stateless, max_moves,
                )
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
                let elite_boards = if elite_board_bonus > 0.0 || board_quality_bonus > 0.0 {
                    elite_boards_path.as_ref().map(|p| {
                        Arc::new(load_training_boards(p, 4).unwrap_or_else(|e| {
                            eprintln!("failed to load --elite-boards {}: {e}", p.display());
                            std::process::exit(1);
                        }))
                    })
                } else {
                    None
                };
                rollout_entity_net(
                    net, &opp, opp_net, opp_temperature, games, threads, seed, all_seats,
                    temperature, stateless, max_moves, gamma, lam, shape_scale, step_penalty,
                    elite_boards, elite_board_bonus, board_quality_bonus, &out_dir,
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
        "synth" | "synth-replay" => {
            use pac_sim::worker::batch_env::synth;
            let path = targets_path.clone().unwrap_or_else(|| {
                eprintln!("--mode {mode} needs --targets");
                std::process::exit(2);
            });
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            let t = text.trim_start();
            let rows: Vec<serde_json::Value> = if t.starts_with('[') {
                serde_json::from_str(t).expect("targets parse")
            } else {
                t.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).expect("jsonl parse")).collect()
            };
            if mode == "synth-replay" {
                let (n, bad) = synth::replay_trajectories(&opp, &rows, &out_dir).unwrap_or_else(|e| {
                    eprintln!("synth-replay failed: {e}");
                    std::process::exit(1);
                });
                println!("RUST_SYNTH_REPLAY episodes={n} mismatched={bad}");
                return;
            }
            let raw = rows.len();
            let rows = pac_sim::worker::holdout_guard::strip_holdout(rows);
            let guarded = raw - rows.len();
            let targets: Vec<synth::Target> =
                rows.iter().filter_map(synth::Target::from_row).skip(target_offset).take(games).collect();
            let net = Arc::new(EntityNet::load(&model_path).unwrap_or_else(|e| {
                eprintln!("failed to load .pacnet {}: {e}", model_path.display());
                std::process::exit(1);
            }));
            let cfg = synth::SynthCfg::from_env(seed, threads, temperature, max_moves);
            let s = synth::synth_targets(net, &opp, targets, cfg, &out_dir).unwrap_or_else(|e| {
                eprintln!("synth failed: {e}");
                std::process::exit(1);
            });
            println!(
                "RUST_SYNTH targets={} guarded={guarded} kept={} decisions={} sec={:.1}",
                s.targets, s.kept, s.decisions, s.elapsed_secs
            );
        }
        "holdout" => {
            let net = if model_path.as_os_str().is_empty() {
                None
            } else {
                Some(Arc::new(EntityNet::load(&model_path).unwrap_or_else(|e| {
                    eprintln!("failed to load .pacnet {}: {e}", model_path.display());
                    std::process::exit(1);
                })))
            };
            let s = eval_holdout_boards(
                net, &opp, &holdout_boards_path, games, holdout_bouts, threads, seed, greedy,
                temperature, stateless, max_moves, opp_net, opp_temperature,
            )
            .unwrap_or_else(|e| {
                eprintln!("holdout failed: {e}");
                std::process::exit(1);
            });
            if let Some(path) = &holdout_games_path {
                let lines: Vec<String> = s.per_game.iter().map(|g| serde_json::to_string(g).unwrap()).collect();
                std::fs::write(path, lines.join("\n") + "\n").unwrap_or_else(|e| {
                    eprintln!("failed to write --holdout-games {}: {e}", path.display());
                    std::process::exit(1);
                });
            }
            println!(
                "RUST_HOLDOUT games={} ref_boards={} bouts={} sec={:.2} holdout_wr={:.1}% holdout_ci={:.1}-{:.1}% mean_dmg={:.2} top2_games={} top2_wr={:.1}% top2_ci={:.1}-{:.1}% top2_dmg={:.2} mean_place={:.2}",
                s.games,
                s.ref_boards,
                s.bouts,
                s.elapsed_secs,
                s.holdout_wr * 100.0,
                s.holdout_ci.0 * 100.0,
                s.holdout_ci.1 * 100.0,
                s.mean_dmg,
                s.top2_games,
                s.top2_wr * 100.0,
                s.top2_ci.0 * 100.0,
                s.top2_ci.1 * 100.0,
                s.top2_dmg,
                s.mean_place,
            );
        }
        "board-value" => {
            let rows = pac_sim::worker::batch_env::read_board_rows(&holdout_boards_path).unwrap_or_else(|e| {
                eprintln!("board-value: {e}");
                std::process::exit(1);
            });
            for row in rows {
                let v = pac_sim::worker::resources::row_value(&row);
                println!("{}", serde_json::json!({"place": row["place"], "elo": row["elo"], "time": row["timeUtc"], "mode": row["gameMode"],
                    "account": row["account"], "value": v, "units": row["units"].as_array().map(|a| a.len())}));
            }
        }
        other => {
            eprintln!("Unknown --mode {other} (expected eval, rollout, or holdout)");
            std::process::exit(2);
        }
    }
}
