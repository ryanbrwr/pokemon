//! Run shared-fleet headroom measurements, matched spending rollouts and value-state capture.
use crate::{
    experiment::{home, local, options, read, run_game, simultaneous_shards},
    preparation::{craft, lock, put, signature},
    research_loop::parallel,
};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};
use pac_fleet::{
    boat::Config,
    bootstrap::Random,
    process::{Result, digest, write_atomic},
    remote::Cloud,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

const ORACLE: u64 = 1650000001;
const PAIRED: u64 = 1700100001;
const CORPUS: u64 = 1520000001;
const ARMS: [(&str, &str); 4] = [
    ("gold", "--oracle-gold=2"),
    ("xp", "--oracle-xp=2"),
    ("rolls", "--oracle-rolls=2"),
    ("lineup", ""),
];
// Python statistics.mean rounds only once, after adding the exact binary fractions.
pub(crate) fn mean(values: &[f64]) -> f64 {
    let sum: BigRational = values
        .iter()
        .map(|v| BigRational::from_float(*v).unwrap())
        .sum();
    (sum / BigInt::from(values.len())).to_f64().unwrap()
}
fn band(values: &[f64]) -> Value {
    let exact = values
        .iter()
        .map(|v| BigRational::from_float(*v).unwrap())
        .collect::<Vec<_>>();
    let common = exact.iter().map(|r| r.denom()).max().unwrap();
    let units = exact
        .iter()
        .map(|r| r.numer() * (common / r.denom()))
        .collect::<Vec<_>>();
    let denom = common * values.len();
    let mut rng = Random::new(246031);
    let n = values.len();
    let select = |rng: &mut Random| (rng.random() * n as f64) as usize;
    let small = units
        .iter()
        .map(ToPrimitive::to_i128)
        .collect::<Option<Vec<_>>>()
        .filter(|v| {
            v.iter()
                .all(|x| x.unsigned_abs() <= i128::MAX as u128 / n as u128)
        });
    let mut boot = Vec::with_capacity(10000);
    for _ in 0..10000 {
        let sum = if let Some(v) = &small {
            BigInt::from((0..n).map(|_| v[select(&mut rng)]).sum::<i128>())
        } else {
            (0..n).fold(BigInt::zero(), |acc, _| acc + &units[select(&mut rng)])
        };
        boot.push(BigRational::new_raw(sum, denom.clone()).to_f64().unwrap());
    }
    boot.sort_unstable_by(f64::total_cmp);
    json!([boot[250], boot[9749]])
}
pub(crate) fn files(dir: &Path, suffix: &str) -> Result<Vec<PathBuf>> {
    let mut entries = vec![];
    for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.is_file() && p.file_name().unwrap().to_string_lossy().ends_with(suffix) {
            entries.push(p);
        }
    }
    entries.sort();
    Ok(entries)
}
fn oracles(dir: &Path) -> Result<Value> {
    let mut report = json!({});
    for (arm, _) in ARMS {
        let mut grouped = BTreeMap::<u64, Vec<f64>>::new();
        let mut places = vec![];
        let mut games = 0;
        for f in files(&dir.join(arm), ".json")? {
            for g in read(&f)?.as_array().ok_or("invalid oracle games")? {
                let order = g["order"].as_array().ok_or("missing game order")?;
                let mut wins = 0;
                for (i, seat) in order.iter().enumerate() {
                    if seat == "challenger" {
                        places.push((i + 1) as f64);
                        wins += order[i + 1..].iter().filter(|s| **s == "incumbent").count();
                    }
                }
                grouped
                    .entry(g["seed"].as_u64().ok_or("missing game seed")?)
                    .or_default()
                    .push(wins as f64 / 16.);
                games += 1;
            }
        }
        if grouped.is_empty() {
            return Err(format!("no oracle games for {arm}"));
        }
        let scores = grouped.values().map(|v| mean(v)).collect::<Vec<_>>();
        report[arm] = json!({"games":games,"score":mean(&scores),"meanPlace":mean(&places),"interval95":band(&scores)});
    }
    Ok(report)
}
fn paired(dir: &Path) -> Result<Value> {
    let mut roots = vec![];
    let mut games = 0;
    for file in files(dir, ".json")? {
        let s = read(&file)?;
        games += s["games"].as_u64().ok_or("missing rollout game count")?;
        roots.extend(
            s["roots"]
                .as_array()
                .ok_or("missing spending roots")?
                .iter()
                .cloned(),
        );
    }
    let mut report = json!({"roots":roots.len(),"games":games,"intents":{}});
    for intent in ["bank", "level", "roll"] {
        let (mut differences, mut alternate, mut baseline) = (vec![], vec![], vec![]);
        for root in &roots {
            let ranks = &root["ranks"];
            let parse = |key: &str| {
                ranks[key]
                    .as_array()?
                    .iter()
                    .map(Value::as_f64)
                    .collect::<Option<Vec<_>>>()
            };
            let (Some(a), Some(b)) = (parse(intent), parse("craft")) else {
                continue;
            };
            if a.len() != b.len() || a.is_empty() {
                continue;
            }
            differences.push(mean(&a) - mean(&b));
            alternate.extend(a);
            baseline.extend(b);
        }
        if differences.len() < 5 {
            continue;
        }
        let left = mean(&alternate);
        let right = mean(&baseline);
        let covariance = mean(
            &alternate
                .iter()
                .zip(&baseline)
                .map(|(a, b)| (a - left) * (b - right))
                .collect::<Vec<_>>(),
        );
        let variance =
            |a: &[f64], m: f64| mean(&a.iter().map(|x| (x - m) * (x - m)).collect::<Vec<_>>());
        let spread = (variance(&alternate, left) * variance(&baseline, right)).sqrt();
        report["intents"][intent] = json!({"roots":differences.len(),"placeChange":mean(&differences),"interval95":band(&differences),"sameFutureCorrelation":if spread>0.{covariance/spread}else{0.},"rootsFavoringIntent":differences.iter().filter(|x|**x<0.).count() as f64/differences.len() as f64});
    }
    Ok(report)
}
enum Job {
    Oracle(&'static str, &'static str, u64),
    Paired(u64),
    Corpus(u64),
}
pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    let opts = options(
        args,
        &["--delete-fleet"],
        &[
            "--boat",
            "--oracle-games",
            "--paired-shards",
            "--corpus-games",
            "--roots",
            "--futures",
        ],
    )?;
    let number = |k: &str, d: usize| -> Result<usize> {
        opts.get(k).map_or(Ok(d), |v| {
            v.last()
                .unwrap()
                .parse()
                .map_err(|_| format!("invalid {k}"))
        })
    };
    let count = number("--boat", 90)?;
    if count == 0 {
        return Err("--boat requires at least one worker".into());
    }
    let roots = number("--roots", 6)?;
    let futures = number("--futures", 6)?;
    if !(1..=128).contains(&roots) || !(2..=32).contains(&futures) {
        return Err("spending search requires 1–128 roots and 2–32 futures".into());
    }
    let out = home(cfg).join("research-fast");
    let _lock = lock(&out)?;
    let craft = craft(cfg);
    let inputs = out.join(".native-inputs");
    fs::create_dir_all(&inputs).map_err(|e| e.to_string())?;
    let lineup = inputs.join("craft-lineup.json");
    let mut policy = read(&craft)?;
    policy["combatLineup"] = 2.into();
    put(&lineup, &policy)?;
    let mut jobs = vec![];
    for i in 0..number("--paired-shards", 60)? {
        jobs.push(Job::Paired(PAIRED + 1000 * i as u64))
    }
    let mut arms = json!({});
    for (name, flag) in ARMS {
        fs::create_dir_all(out.join("oracle").join(name)).map_err(|e| e.to_string())?;
        arms[name] = if flag.is_empty() {
            json!([])
        } else {
            json!([flag])
        };
        for offset in (0..number("--oracle-games", 512)? / 2).step_by(32) {
            jobs.push(Job::Oracle(name, flag, ORACLE + offset as u64));
        }
    }
    for d in ["paired", "corpus"] {
        fs::create_dir_all(out.join(d)).map_err(|e| e.to_string())?;
    }
    for i in 0..number("--corpus-games", 4096)? / 32 {
        jobs.push(Job::Corpus(CORPUS + 128 * i as u64));
    }
    let reg = out.join("manifest.json");
    let spec = json!({"bundleSha256":signature(cfg,&out,"self-play.cjs")?,"craftSha256":digest(&craft)?,"shardGames":64,"oracleSeed":ORACLE,"pairedSeed":PAIRED,"corpusSeed":CORPUS,"oracles":arms,"roots":roots,"futures":futures});
    if reg.is_file() {
        if read(&reg)? != spec {
            return Err("registered research inputs differ".into());
        }
    } else {
        put(&reg, &spec)?;
    }
    let start = Instant::now();
    let cloud = if local() {
        None
    } else {
        Some(Cloud::research(
            cfg.clone(),
            &out,
            count,
            1,
            !opts.contains_key("--delete-fleet"),
        )?)
    };
    parallel(jobs.len(), simultaneous_shards(count), |i| {
        let (leaf, artifact, mut argv, oracle) = match jobs[i] {
            Job::Paired(seed) => (
                out.join("paired").join(seed.to_string()),
                "spending-search.json",
                vec![
                    format!("--spending-search={}", craft.display()),
                    format!("--seed={seed}"),
                    format!("--roots={roots}"),
                    format!("--futures={futures}"),
                ],
                false,
            ),
            Job::Corpus(seed) => (
                out.join("corpus").join(seed.to_string()),
                "value-states.jsonl.gz",
                vec![
                    format!("--candidate={}", craft.display()),
                    format!("--opponent={}", craft.display()),
                    format!("--seed={seed}"),
                    "--validation-games=32".into(),
                    "--capture-value-states".into(),
                    "--explore-spending=0.3".into(),
                ],
                false,
            ),
            Job::Oracle(name, flag, seed) => {
                let c = if name == "lineup" { &lineup } else { &craft };
                let mut argv = vec![
                    format!("--candidate={}", c.display()),
                    format!("--opponent={}", craft.display()),
                    format!("--seed={}", seed - 1000000),
                    "--validation-games=64".into(),
                ];
                if !flag.is_empty() {
                    argv.push(flag.into());
                }
                (
                    out.join("oracle").join(name).join(seed.to_string()),
                    "validation.json",
                    argv,
                    true,
                )
            }
        };
        let saved = leaf.with_extension(if artifact.ends_with("gz") {
            "jsonl.gz"
        } else {
            "json"
        });
        if saved.is_file() {
            return Ok(());
        }
        let target = leaf.join(artifact);
        argv.extend([
            "--workers=16".into(),
            format!("--output={}", leaf.display()),
        ]);
        run_game(cfg, cloud.as_ref(), &argv, &target, None)?;
        if oracle {
            let v = read(&target)?;
            let values = v["validation"][0]["results"]
                .as_array()
                .ok_or("missing validation results")?
                .iter()
                .map(|g| json!({"seed":g["seed"],"order":g["order"]}))
                .collect::<Vec<_>>();
            put(&saved, &json!(values))?;
        } else {
            write_atomic(&saved, &fs::read(&target).map_err(|e| e.to_string())?)?;
        }
        fs::remove_dir_all(leaf).map_err(|e| e.to_string())
    })?;
    drop(cloud);
    let elapsed = start.elapsed().as_secs_f64().round() as u64;
    let result = json!({"manifestSha256":digest(&reg)?,"seconds":elapsed,"oracles":oracles(&out.join("oracle"))?,"paired":paired(&out.join("paired"))?,"corpusShards":files(&out.join("corpus"),".jsonl.gz")?.len()});
    put(&out.join("report.json"), &result)?;
    println!("{result}");
    Ok(())
}
