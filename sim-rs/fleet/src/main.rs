//! Boat fleet lifecycle, concurrent shard scheduling, and local training orchestration.
mod audits;
mod final_boards;
mod tournament;
mod benchmark;
mod matched_audits;
mod evaluate_craft;
mod promotion;
mod search_pilot;
mod search_futures;
mod runtime_bench;
mod search_summary;
use pac_fleet::boat;
use pac_fleet::bootstrap;
use pac_fleet::daemon;
mod gradient_audit;
use pac_fleet::process;
use pac_fleet::remote;
mod wave;
use boat::{Config, Fleet};
use process::Result;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::Arc,
    thread,
    time::Duration,
};

fn strings(v: &Value) -> Result<Vec<String>> {
    serde_json::from_value(v.clone()).map_err(|e| e.to_string())
}
fn reply(f: &Fleet, v: &Value) -> Result<Value> {
    let opt = |key: &str| v[key].as_str().ok_or_else(|| format!("missing {key}"));
    match opt("op")? {
        "acquire" => Ok(json!(f.acquire(v["timeout"].as_u64().unwrap_or(1200))?)),
        "release" => {
            f.release(opt("machine")?);
            Ok(Value::Null)
        }
        "info" => Ok(f.info()),
        "run" => Ok(json!(f.run(
            opt("script")?,
            opt("name")?,
            &strings(&v["args"])?,
            v["timeout"].as_u64().unwrap_or(560)
        )?)),
        "call" => {
            let (code, out, err) = f
                .config
                .call(&strings(&v["args"])?, v["timeout"].as_u64().unwrap_or(20))?;
            Ok(json!({"returncode":code,"stdout":out,"stderr":err}))
        }
        op => Err(format!("unknown operation {op}")),
    }
}
fn emit(id: Value, v: Result<Value>) {
    let result = match v {
        Ok(x) => json!({"id":id,"result":x}),
        Err(e) => json!({"id":id,"error":e}),
    };
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{result}");
    let _ = out.flush();
}
fn serve(f: Arc<Fleet>) -> Result<()> {
    emit(Value::Null, Ok(json!({"ready":true})));
    let close_id = thread::scope(|scope| -> Result<Option<Value>> {
        for line in io::stdin().lock().lines() {
            let v: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            if v["op"] == "close" {
                return Ok(Some(v["id"].clone()));
            }
            let f = f.clone();
            scope.spawn(move || emit(v["id"].clone(), reply(&f, &v)));
        }
        Ok(None)
    });
    let done = f.close();
    if let Some(id) = close_id? {
        emit(id, done.clone().map(|_| Value::Null));
    }
    done
}
fn number(s: Option<&String>, default: usize) -> Result<usize> {
    s.map_or(Ok(default), |n| {
        n.parse().map_err(|_| format!("invalid integer: {n}"))
    })
}
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let op = args.first().map(String::as_str).unwrap_or("status");
    if matches!(op, "checkpoint-incumbent" | "select-training-parent") {
        let result = if op == "checkpoint-incumbent" {
            promotion::incumbent(&args[1..])?
        } else {
            promotion::parent(&args[1..])?
        };
        println!("{result}");
        return Ok(());
    }
    if matches!(op,"compare-board-audits"|"compare-round-audits"){return matched_audits::cli(op,&args[1..]);}
    let config = Config::load()?;
    match op {
        "compare-native-finals" => println!("{}", final_boards::compare(&args[1..])?),
        "train-tournament" => tournament::run(&config,&args[1..])?,
        "capture-winner-boards" => println!("{}",final_boards::capture(&config,&args[1..])?),
        "evaluate-craft"=>evaluate_craft::cli(&config,&args[1..])?,
        "boat-fork-probe" | "boat-profile" | "boat-speed" | "boat-bench-warm" => runtime_bench::run(&config,op,&args[1..])?,
        "audit-search-futures" => println!("{}",search_futures::run(&config,&args[1..])?),
        "train-search-pilot" => println!("{}", search_pilot::run(&config, &args[1..])?),
        "compare-league" => println!("{}", promotion::compare_league(&args[1..])?),
        "evaluate-incumbent" => println!("{}", promotion::evaluate_incumbent(&config, &args[1..])?),
        "gradient-audit" => println!(
            "{}",
            gradient_audit::run(std::path::Path::new(
                args.get(1).ok_or("missing wave folder")?
            ))?
        ),
        "compare-checkpoints" | "supports-compare" => {
            benchmark::cli(&config, &args[1..], op == "supports-compare")?
        }
        "supports-wave" => wave::supports(&config, &args[1..])?,
        "stop-daemons" => daemon::stop_all(std::path::Path::new(
            args.get(1).ok_or("missing daemon directory")?,
        ))?,
        "worker-shard" | "worker-eval" | "worker-corpus" | "worker-search" => remote::worker_shard(&args[1..], op)?,
        "verify-file" => {
            if args.len() != 3 || wave::digest(std::path::Path::new(&args[1]))? != args[2] {
                return Err("worker input digest differs".into());
            }
        }
        "receive-file" => {
            if args.len() < 4 {
                return Err("receive-file PATH DIGEST CHUNKS".into());
            };
            remote::receive(std::path::Path::new(&args[1]), &args[2], &args[3..])?;
        }
        "publish-file" => {
            if args.len() != 4 || wave::digest(std::path::Path::new(&args[1]))? != args[3] {
                return Err("staged input digest differs".into());
            };
            std::fs::rename(&args[1], &args[2]).map_err(|e| e.to_string())?;
        }
        "train-wave" | "plan-wave" => wave::execute(config, &args[1..], op == "plan-wave")?,
        "boat-validation" => pac_fleet::boat_validation::launch(&config,&args[1..])?,
        "validation-worker" => pac_fleet::boat_validation::worker(&args[1..])?,
        "install-workspace" => pac_fleet::installer::run(&config,&args[1..])?,
        "shard-games" => {
            let total = number(args.get(1), 0)? as u64;
            let workers = number(args.get(2), 0)? as u64;
            let sizes = if args.len() > 3 {
                args[3..]
                    .iter()
                    .map(|s| s.parse::<u64>().map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>>>()?
            } else {
                vec![64, 32, 16]
            };
            println!("{}", boat::shard_games(total, workers, &sizes)?);
        }
        "status" => {
            let live = config.list(false)?;
            let n = config
                .registered()?
                .iter()
                .filter(|m| live.contains(*m))
                .count();
            println!(
                "{n} registered Boat workers are alive ({} sandboxes on the account).",
                live.len()
            );
        }
        "down" => println!("Deleted {} registered Boat workers.", config.down()?),
        "up" => {
            let path = std::env::temp_dir().join(format!("pac-warm-{}", std::process::id()));
            std::fs::create_dir(&path).map_err(|e| e.to_string())?;
            let result = (|| {
                let f = Fleet::open(config, path.clone(), number(args.get(1), 240)?, true, 1)?;
                while f.info()["booting"] == true {
                    thread::sleep(Duration::from_millis(100));
                }
                let info = f.info();
                let count = info["machines"].as_array().unwrap().len();
                f.close()?;
                if count == 0 {
                    return Err(format!(
                        "no registered workers became ready: {}",
                        info["errors"]
                    ));
                }
                println!("{count} Boat workers are warm.");
                Ok(())
            })();
            let _ = std::fs::remove_dir(&path);
            result?;
        }
        "serve" => serve(Fleet::open(
            config,
            PathBuf::from(args.get(1).ok_or("serve requires input directory")?),
            number(args.get(2), 240)?,
            args.get(3).is_none_or(|s| s != "0"),
            number(args.get(4), 1)?,
        )?)?,
        "help" | "--help" => println!(
            "pac-fleet up [COUNT] | status | down | serve INPUTS COUNT KEEP SLOTS | shard-games GAMES WORKERS [SIZES...]"
        ),
        _ => return Err(format!("unknown fleet command {op}")),
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("pac-fleet: {e}");
        std::process::exit(
            if std::env::args()
                .nth(1)
                .is_some_and(|x| x.starts_with("supports-"))
            {
                2
            } else {
                1
            },
        )
    }
}
