//! Replay-board measurements for policy variants, with mirrored lobby bootstrap intervals.
use crate::{
    experiment::{home, local, options, policy, read, run_game, simultaneous_shards, worker},
    greedy::shard_games,
    history::pairs,
    preparation::{lock, put},
    research_loop::parallel,
};
use pac_fleet::{
    boat::Config,
    bootstrap::means,
    process::{Result, digest},
    remote::Cloud,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, time::Instant};

fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| format!("expected measurement, got {v}"))
}

fn unit_census(profiles: &[&Value]) -> Result<Value> {
    if profiles.is_empty() {
        return Err("missing stage-22 profiles".into());
    }
    let mut view = json!({"boards":profiles.len()});
    for key in ["units", "threeStar", "tiers", "deepTraits"] {
        let values = profiles
            .iter()
            .map(|p| number(&p[key]))
            .collect::<Result<Vec<_>>>()?;
        view[key] = (values.iter().sum::<f64>() / profiles.len() as f64).into();
    }
    for rarity in [
        "COMMON",
        "UNCOMMON",
        "RARE",
        "EPIC",
        "ULTRA",
        "UNIQUE",
        "LEGENDARY",
    ] {
        view[rarity.to_lowercase()] = (profiles
            .iter()
            .map(|p| p["rarity"][rarity].as_f64().unwrap_or_default())
            .sum::<f64>()
            / profiles.len() as f64)
            .into();
    }
    Ok(view)
}
fn item_census(studies: &[&Value]) -> Result<Value> {
    let mut holders = BTreeMap::<usize, usize>::new();
    let mut counts = serde_json::Map::new();
    for s in studies {
        for unit in s["census"].as_array().ok_or("missing item census")? {
            let items = unit[1].as_array().ok_or("missing equipped items")?;
            *holders.entry(items.len()).or_default() += 1;
            for item in items {
                let key = item.as_str().ok_or("invalid item")?;
                counts.insert(
                    key.into(),
                    (counts.get(key).and_then(Value::as_u64).unwrap_or(0) + 1).into(),
                );
            }
        }
    }
    let mut ordered = counts.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(_, v)| std::cmp::Reverse(v.as_u64().unwrap()));
    let n = studies.len().max(1) as f64;
    let mut top = json!({});
    for (name, v) in ordered.iter().take(14) {
        let mean = number(v)? / n;
        top[*name] = format!("{mean:.2}").parse::<f64>().unwrap().into();
    }
    let mut frequencies = json!({});
    for (length, count) in holders {
        frequencies[length.to_string()] = (count as f64 / n).into();
    }
    let mut rates = json!({});
    for arm in ["asPlayed", "bothWithoutItems", "stackedOnTank"] {
        let sum = |key: &str| {
            studies
                .iter()
                .map(|s| s[arm][key].as_u64().unwrap_or(0))
                .sum::<u64>()
        };
        rates[arm] = (sum("wins") as f64 / sum("fights").max(1) as f64).into();
    }
    Ok(
        json!({"boards":studies.len(),"itemsPerBoard":counts.values().map(|x|x.as_u64().unwrap()).sum::<u64>() as f64/n,"unitsByItemCount":frequencies,"topItems":top,"studyWinRates":rates}),
    )
}

fn summary(games: &[Value], name: &str) -> Result<Value> {
    let mut curves = json!({});
    let mut census = json!({});
    for (policy, mut label) in [("challenger", "variant"), ("incumbent", "baseline")] {
        if name == "stage" {
            label = if policy == "challenger" {
                "craft-v3"
            } else {
                "old-craft"
            };
        }
        let mut totals = BTreeMap::<u64, [f64; 4]>::new();
        let mut profiles = vec![];
        let mut items = vec![];
        for game in games {
            for row in game["stageMatched"]
                .as_array()
                .ok_or("missing stage matches")?
            {
                if row["policy"] != policy {
                    continue;
                }
                let stage = row["stage"].as_u64().ok_or("missing stage")?;
                let acc = totals.entry(stage).or_default();
                acc[0] += number(&row["wins"])?;
                acc[1] += number(&row["fights"])?;
                acc[2] += 1.;
                acc[3] += row["life"].as_f64().unwrap_or(0.);
                if row["profile"].is_object() {
                    profiles.push(&row["profile"])
                }
                if stage == 22 && row["items"].is_object() {
                    items.push(&row["items"])
                }
            }
        }
        let mut line = json!({});
        for (stage, [wins, fights, boards, life]) in totals {
            let rate = wins / fights.max(1.);
            line[stage.to_string()] = if name == "stage" {
                json!({"boards":boards as u64,"life":life/boards,"winRate":rate})
            } else {
                json!(rate)
            };
        }
        curves[label] = line;
        if !matches!(name, "stage" | "itempolicy") {
            census[label] = if name == "itemtable" {
                item_census(&items)?
            } else {
                unit_census(&profiles)?
            };
        }
    }
    if name == "stage" {
        return Ok(curves);
    }
    let scores = pairs(games)?.into_values().collect::<Vec<_>>();
    if scores.is_empty() {
        return Err("no stage matches".into());
    }
    let boot = means(&scores, 246031, 4000);
    let mut report = json!({"games":games.len(),"placement":scores.iter().sum::<f64>()/scores.len() as f64,"interval95":[boot[100],boot[3899]],"winRateVsReplayBoards":curves});
    if name != "itempolicy" {
        report["stage22"] = census;
    }
    Ok(report)
}

pub fn run(cfg: &Config, name: &str, args: &[String]) -> Result<()> {
    let catalog: Value =
        serde_json::from_str(include_str!("stage-campaigns.json")).map_err(|e| e.to_string())?;
    let spec = &catalog[name];
    let seed = spec["seed"].as_u64().ok_or("unknown stage campaign")?;
    let batch = spec["batch"].as_u64().unwrap();
    let opts = options(args, &["--delete-fleet"], &["--games", "--boat"])?;
    let arg = |k: &str, d: usize| -> Result<usize> {
        opts.get(k).map_or(Ok(d), |v| {
            v.last()
                .unwrap()
                .parse()
                .map_err(|_| format!("invalid {k}"))
        })
    };
    let requested = arg("--games", spec["games"].as_u64().unwrap() as usize)?;
    let machines = arg("--boat", spec["boat"].as_u64().unwrap() as usize)?;
    if machines == 0 || requested < 2 {
        return Err("at least one worker and two mirrored games required".into());
    }
    let out = home(cfg).join(spec["dir"].as_str().unwrap());
    let _lock = lock(&out)?;
    let adopted = policy(cfg, "baseline")?;
    let opponent = if name == "stage" {
        policy(cfg, "craft")?
    } else {
        adopted.clone()
    };
    let bands = spec["bands"].as_object().unwrap();
    let mut jobs = vec![];
    let mut models = BTreeMap::new();
    for (arm, settings) in bands {
        let dir = out.join(arm);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut model = read(&adopted)?;
        if name != "stage" {
            for option in settings[1].as_str().unwrap().split(',') {
                let key = option.trim_end_matches(|c: char| c.is_ascii_digit());
                let value = option[key.len()..].parse::<u64>().unwrap_or(1);
                model[key] = value.into();
            }
        }
        let path = out.join(".native-inputs").join(format!("{arm}.json"));
        models.insert(arm, (path, model));
        for offset in (0..requested as u64 / 2).step_by(batch as usize / 2) {
            if !dir.join(format!("{}.json", seed + offset)).is_file() {
                jobs.push((arm, seed + offset));
            }
        }
    }
    let legacy = out.join("self-play.cjs");
    let binary = if local() {
        worker(cfg)
    } else {
        cfg.worker.clone()
    };
    let signature = if jobs.is_empty() && legacy.is_file() {
        digest(&legacy)?
    } else {
        digest(&binary)?
    };
    let reg = out.join("manifest.json");
    let mut baseline_hash = digest(&adopted)?;
    if jobs.is_empty() && reg.is_file() && legacy.is_file() {
        let registered = read(&reg)?;
        let hash = registered["baselineSha256"]
            .as_str()
            .ok_or("missing baseline digest")?;
        if hash != baseline_hash {
            let policies =
                fs::read_dir(cfg.root.join("full-match/benchmark")).map_err(|e| e.to_string())?;
            let archived = policies
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .any(|p| digest(&p).is_ok_and(|d| d == hash));
            if !archived {
                return Err("registered historical baseline is unavailable".into());
            }
            baseline_hash = hash.into();
        }
    }
    let manifest =
        json!({"bundleSha256":signature,"baselineSha256":baseline_hash,"seed":seed,"bands":bands});
    if reg.exists() && read(&reg)? != manifest {
        return Err(
            "registered stage campaign inputs differ; use a fresh PAC_EXPERIMENT_DIR".into(),
        );
    }
    if !reg.exists() {
        put(&reg, &manifest)?;
    }
    let start = Instant::now();
    let cloud = if jobs.is_empty() || local() {
        None
    } else {
        Some(Cloud::research(
            cfg.clone(),
            &out,
            machines,
            1,
            !opts.contains_key("--delete-fleet"),
        )?)
    };
    if !jobs.is_empty() {
        fs::create_dir_all(out.join(".native-inputs")).map_err(|e| e.to_string())?;
        for (path, model) in models.values() {
            put(path, model)?;
        }
    }
    let replay = cfg.root.join(".full-build/experiments/replay-boards.json");
    parallel(jobs.len(), simultaneous_shards(machines), |i| {
        let (arm, seed) = jobs[i];
        let leaf = out.join(arm).join(seed.to_string());
        let target = leaf.join("validation.json");
        let mut argv = vec![
            format!("--candidate={}", models[arm].0.display()),
            format!("--opponent={}", opponent.display()),
            format!("--seed={}", seed - 1_000_000),
            format!("--validation-games={batch}"),
            "--workers=16".into(),
            "--stage-matched".into(),
            format!("--output={}", leaf.display()),
        ];
        if name == "itemtable" {
            argv.push("--item-study".into());
        }
        run_game(cfg, cloud.as_ref(), &argv, &target, Some(&replay))?;
        let v = read(&target)?;
        let rows = v["validation"][0]["results"]
            .as_array()
            .ok_or("missing validation results")?
            .iter()
            .map(|g| {
                let mut row = json!({"seed":g["seed"],"stageMatched":g["stageMatched"]});
                if name != "stage" {
                    row["order"] = g["order"].clone();
                }
                row
            })
            .collect::<Vec<_>>();
        put(&leaf.with_extension("json"), &json!(rows))
    })?;
    let mut report = json!({"manifestSha256":digest(&reg)?,"seconds":start.elapsed().as_secs_f64().round() as u64});
    for arm in bands.keys() {
        let summary = summary(&shard_games(&out.join(arm))?, name)?;
        if name == "stage" {
            report["policies"] = summary;
        } else {
            report["arms"][arm] = summary;
        }
    }
    put(&out.join("report.json"), &report)?;
    println!("{report}");
    Ok(())
}
