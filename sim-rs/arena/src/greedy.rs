//! Reproduce the early-greedy purchase and fielding experiment.
use crate::{
    experiment::{home, local, options, read, run_game, simultaneous_shards, worker},
    history::pairs,
    preparation::{craft, lock, put},
    research_loop::parallel,
};
use pac_fleet::{
    boat::Config,
    bootstrap::means,
    process::{Result, digest},
    remote::Cloud,
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};

const SEED: u64 = 1_950_000_001;
const ARMS: [(&str, &[&str]); 4] = [
    ("both-through-10", &["--early-greedy=10"]),
    (
        "buy-through-10",
        &["--early-greedy=10", "--early-greedy-mode=buy"],
    ),
    (
        "field-through-10",
        &["--early-greedy=10", "--early-greedy-mode=field"],
    ),
    ("both-through-20", &["--early-greedy=20"]),
];

pub(crate) fn shard_games(dir: &Path) -> Result<Vec<Value>> {
    let mut paths = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .map(|e| e.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>>>()?;
    paths.sort();
    let mut games = vec![];
    for path in paths {
        if path.extension().is_some_and(|ext| ext == "json") {
            games.extend_from_slice(read(&path)?.as_array().ok_or("invalid validation shard")?);
        }
    }
    Ok(games)
}

fn summarize(dir: &Path) -> Result<Value> {
    let games = shard_games(dir)?;
    let scores = pairs(&games)?.into_values().collect::<Vec<_>>();
    if scores.is_empty() {
        return Err("no paired greedy results".into());
    }
    let draws = means(&scores, 246031, 4000);
    let total = |key: &str| {
        games
            .iter()
            .map(|g| g["greedyStats"][key].as_u64().unwrap_or(0))
            .sum::<u64>()
    };
    let preparations = total("preparations").max(1) as f64;
    let mut per = json!({});
    for key in ["purchases", "swaps", "errors"] {
        per[key] = (total(key) as f64 / preparations).into();
    }
    Ok(
        json!({"games":games.len(),"score":scores.iter().sum::<f64>()/scores.len() as f64,"interval95":[draws[100],draws[3899]],"perPreparation":per}),
    )
}

pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    let opts = options(args, &[], &["--boat", "--games"])?;
    let number = |key: &str, default: usize| -> Result<usize> {
        opts.get(key).map_or(Ok(default), |v| {
            v.last()
                .unwrap()
                .parse()
                .map_err(|_| format!("invalid {key}"))
        })
    };
    let count = number("--boat", 90)?;
    let games = number("--games", 1024)?;
    if count == 0 || games < 2 {
        return Err("greedy study needs at least one worker and two mirrored games".into());
    }
    let out = home(cfg).join("early-greedy");
    let _lock = lock(&out)?;
    let policy = craft(cfg);
    let mut arm_flags = json!({});
    let mut jobs = vec![];
    for (arm, flags) in ARMS {
        arm_flags[arm] = json!(flags);
        let dir = out.join(arm);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for offset in (0..games / 2).step_by(8) {
            let seed = SEED + offset as u64;
            if !dir.join(format!("{seed}.json")).exists() {
                jobs.push((arm, flags, seed));
            }
        }
    }
    let registration = out.join("manifest.json");
    let historical = out.join("self-play.cjs");
    let binary = if local() {
        worker(cfg)
    } else {
        cfg.worker.clone()
    };
    let signature = if jobs.is_empty() && historical.is_file() {
        digest(&historical)?
    } else {
        digest(&binary)?
    };
    let manifest = json!({"bundleSha256":signature,"craftSha256":digest(&policy)?,"arms":arm_flags,"seed":SEED});
    if registration.exists() && read(&registration)? != manifest {
        return Err(
            "registered greedy inputs differ; choose a fresh PAC_EXPERIMENT_DIR for this worker"
                .into(),
        );
    }
    if !registration.exists() {
        put(&registration, &manifest)?
    }
    let start = Instant::now();
    let cloud = if jobs.is_empty() || local() {
        None
    } else {
        Some(Cloud::research(cfg.clone(), &out, count, 1, true)?)
    };
    parallel(jobs.len(), simultaneous_shards(count), |i| {
        let (arm, flags, seed) = jobs[i];
        let leaf = out.join(arm).join(seed.to_string());
        let target = leaf.join("validation.json");
        let mut argv = vec![
            format!("--candidate={}", policy.display()),
            format!("--opponent={}", policy.display()),
            format!("--seed={}", seed - 1_000_000),
            "--validation-games=16".into(),
            "--workers=16".into(),
            format!("--output={}", leaf.display()),
        ];
        argv.extend(flags.iter().map(|s| s.to_string()));
        run_game(cfg, cloud.as_ref(), &argv, &target, None)?;
        let trial = read(&target)?;
        let rows = trial["validation"][0]["results"]
            .as_array()
            .ok_or("missing greedy results")?
            .iter()
            .map(|g| {
                let mut r = json!({"seed":g["seed"],"order":g["order"]});
                if let Some(stats) = g.get("greedyStats") {
                    r["greedyStats"] = stats.clone();
                }
                r
            })
            .collect::<Vec<_>>();
        put(&leaf.with_extension("json"), &json!(rows))
    })?;
    let mut arms = json!({});
    for (arm, _) in ARMS {
        arms[arm] = summarize(&out.join(arm))?;
    }
    let report = json!({"manifestSha256":digest(&registration)?,"seconds":start.elapsed().as_secs_f64().round() as u64,"arms":arms});
    put(&out.join("report.json"), &report)?;
    println!("{report}");
    Ok(())
}
