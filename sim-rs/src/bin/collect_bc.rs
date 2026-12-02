use pac_sim::policy::Policy;
use pac_sim::worker::batch_env::collect_dagger_bc;
use pac_sim::worker::entity_net::EntityNet;
use std::path::PathBuf;
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut games: usize = 4000;
    let mut threads: usize = std::thread::available_parallelism()
        .map(|n| n.get().min(32))
        .unwrap_or(8);
    let mut seed: i64 = 500_001;
    let mut teacher_path: Option<PathBuf> = None;
    let mut opponent_path: Option<PathBuf> = None;
    let mut student_path: Option<PathBuf> = None;
    let mut teacher_pacnet_path: Option<PathBuf> = None;
    let mut beta: f32 = 1.0;
    let mut out_dir = PathBuf::from(".full-build/m1/bc_csr");
    let mut all_seats = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--games" => {
                i += 1;
                games = args[i].parse().expect("invalid --games");
            }
            "--threads" => {
                i += 1;
                threads = args[i].parse().expect("invalid --threads");
            }
            "--seed" => {
                i += 1;
                seed = args[i].parse().expect("invalid --seed");
            }
            "--teacher" => {
                i += 1;
                teacher_path = Some(PathBuf::from(&args[i]));
            }
            "--opponent" => {
                i += 1;
                opponent_path = Some(PathBuf::from(&args[i]));
            }
            "--student" => {
                i += 1;
                student_path = Some(PathBuf::from(&args[i]));
            }
            "--teacher-pacnet" => {
                i += 1;
                teacher_pacnet_path = Some(PathBuf::from(&args[i]));
            }
            "--beta" => {
                i += 1;
                beta = args[i].parse().expect("invalid --beta");
            }
            "--out" => {
                i += 1;
                out_dir = PathBuf::from(&args[i]);
            }
            "--all-seats" => {
                all_seats = true;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let policy = match teacher_path {
        Some(ref p) => {
            let text = std::fs::read_to_string(p)
                .unwrap_or_else(|e| panic!("failed to read teacher policy {}: {e}", p.display()));
            let val: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("failed to parse JSON {}: {e}", p.display()));
            Policy::from_value(&val)
                .unwrap_or_else(|e| panic!("failed to load teacher policy {}: {e}", p.display()))
        }
        None => Policy::default(),
    };

    let student = student_path.as_ref().map(|p| {
        Arc::new(EntityNet::load(p).unwrap_or_else(|e| {
            panic!("failed to load student .pacnet {}: {e}", p.display())
        }))
    });
    let teacher_net = teacher_pacnet_path.as_ref().map(|p| {
        Arc::new(EntityNet::load(p).unwrap_or_else(|e| {
            panic!("failed to load teacher .pacnet {}: {e}", p.display())
        }))
    });

    let opp_policy = match opponent_path {
        Some(ref p) => {
            let text = std::fs::read_to_string(p)
                .unwrap_or_else(|e| panic!("failed to read opponent policy {}: {e}", p.display()));
            let val: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("failed to parse JSON {}: {e}", p.display()));
            Policy::from_value(&val)
                .unwrap_or_else(|e| panic!("failed to load opponent policy {}: {e}", p.display()))
        }
        None => policy.clone(),
    };

    let summary = collect_dagger_bc(
        games,
        threads,
        seed,
        &policy,
        &opp_policy,
        all_seats,
        student,
        teacher_net,
        beta,
        &out_dir,
    )
        .unwrap_or_else(|e| {
            eprintln!("collect_bc failed: {e}");
            std::process::exit(1);
        });

    let mb = summary.total_bytes as f64 / (1024.0 * 1024.0);
    println!(
        "Collected {} episodes from {} lobbies ({} decisions, avg_e={:.1}, avg_a={:.1}) in {:.2}s ({:.2} ep/s, {} threads) | mean placement: {:.2} | saved {} ({:.1} MB CSR .npy)",
        summary.episodes,
        summary.lobbies,
        summary.decisions,
        summary.avg_entities,
        summary.avg_actions,
        summary.elapsed_secs,
        summary.episodes as f64 / summary.elapsed_secs.max(1e-6),
        threads,
        summary.mean_placement,
        out_dir.display(),
        mb,
    );
}
