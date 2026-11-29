//! Price-list and economy-ledger experiments followed by a seeded policy parameter search.
use crate::{
    board_campaigns::{Session, argv, pair_scores, placement, registration, rows, spec},
    experiment::{home, options, read, simultaneous_shards},
    preparation::{craft, lock, put},
    research_campaign::mean,
    research_loop::parallel,
};
use pac_fleet::{
    boat::Config,
    bootstrap::Random,
    process::{Result, digest},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Instant,
};
const AUDIT: u64 = 1710000001;
const PRICE: u64 = 1720000001;
const SEARCH: u64 = 1800000001;
const FINAL: u64 = 1900000001;
fn n(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.)
}
fn ledger(seats: &[&Value]) -> Result<Value> {
    if seats.is_empty() {
        return Err("empty gold audit".into());
    }
    let total = |key: &str| seats.iter().map(|s| n(&s[key])).sum::<f64>();
    let count = seats.len() as f64;
    let rounds = total("rounds");
    let mut totals = BTreeMap::<&str, f64>::new();
    for seat in seats {
        for (k, v) in seat["rows"].as_object().ok_or("missing economy ledger")? {
            if let Some((_, key)) = k.rsplit_once('/') {
                *totals.entry(key).or_default() += n(v);
            }
        }
    }
    let t = |k: &str| totals.get(k).copied().unwrap_or(0.);
    let bought = -t("buy");
    let sold = t("sell");
    let retained = total("retained");
    let rolls = t("rerolls");
    let empty = t("emptyRerolls");
    Ok(
        json!({"seats":seats.len(),"roundsPerSeat":rounds/count,"perRound":{"income":t("income")/rounds,"interest":t("interest")/rounds,"boughtUnits":bought/rounds,"soldUnits":sold/rounds,"rerollGold":-t("reroll")/rounds,"xpGold":-t("xp")/rounds,"other":t("other")/rounds},"perSeat":{"endGoldUnspent":total("endGold")/count,"boardValueAtEnd":retained/count,"lostOnResale":(bought-sold-retained)/count,"rerolls":rolls/count,"freeRerolls":t("freeRerolls")/count,"rerollsWithNoPurchase":empty/count,"unitsBought":t("buys")/count},"emptyRerollShare":if rolls==0.{0.}else{empty/rolls}}),
    )
}
fn gold(games: &[Value]) -> Result<Value> {
    let seats = games
        .iter()
        .flat_map(|g| g["goldAudit"].as_array().into_iter().flatten())
        .collect::<Vec<_>>();
    let rounds = seats.iter().map(|s| n(&s["rounds"])).sum::<f64>();
    let keys = seats
        .iter()
        .flat_map(|s| s["rows"].as_object().into_iter().flatten().map(|(k, _)| k))
        .collect::<BTreeSet<_>>();
    let mut phases = json!({});
    for k in keys {
        phases[k] = (seats.iter().map(|s| n(&s["rows"][k])).sum::<f64>() / rounds).into();
    }
    Ok(
        json!({"all":ledger(&seats)?,"top4":ledger(&seats.iter().copied().filter(|s|n(&s["place"])<=4.).collect::<Vec<_>>())?,"bottom4":ledger(&seats.iter().copied().filter(|s|n(&s["place"])>4.).collect::<Vec<_>>())?,"byPhasePerRound":phases}),
    )
}
fn mutate(policy: &Value, rng: &mut Random, changes: usize, bounds: &Value) -> Value {
    let mut keys = bounds.as_object().unwrap().keys().collect::<Vec<_>>();
    keys.sort();
    let mut v = policy.clone();
    for idx in rng.sample(keys.len(), changes) {
        let k = keys[idx];
        let range = &bounds[k];
        let lo = n(&range[0]) as i64;
        let hi = n(&range[1]) as i64;
        let step = (((hi - lo) as f64 / 8.).round_ties_even() as i64).max(1)
            * [-2, -1, 1, 2][rng.below(4)];
        v[k] = (n(&v[k]) as i64 + step).clamp(lo, hi).into();
    }
    v
}
struct Task {
    name: String,
    policy: Value,
    seed: u64,
    games: usize,
    flags: Vec<String>,
}
fn evaluate(
    folder: &Path,
    tasks: &[Task],
    craft: &Path,
    workers: usize,
    session: Option<&Session>,
) -> Result<Vec<(String, Vec<Value>)>> {
    let mut jobs = vec![];
    let configs = folder.join(".native-inputs");
    if session.is_some() {
        fs::create_dir_all(&configs).map_err(|e| e.to_string())?;
    }
    for (i, t) in tasks.iter().enumerate() {
        if session.is_some() {
            fs::create_dir_all(folder.join(&t.name)).map_err(|e| e.to_string())?;
            put(&configs.join(format!("{}.json", t.name)), &t.policy)?;
        }
        for o in (0..t.games / 2).step_by(8) {
            jobs.push((i, t.seed + o as u64));
        }
    }
    parallel(jobs.len(), simultaneous_shards(workers), |i| {
        let (idx, seed) = jobs[i];
        let t = &tasks[idx];
        let target = folder.join(&t.name).join(format!("{seed}.json"));
        if target.is_file() {
            return Ok(());
        }
        let session =
            session.ok_or_else(|| format!("missing archived ladder shard {}", target.display()))?;
        let dir = target.with_extension("work");
        let mut args = argv(
            &configs.join(format!("{}.json", t.name)),
            craft,
            seed - 1000000,
            16,
            &dir,
        );
        args.extend(t.flags.clone());
        let results = session.play(&args, &dir, None, None)?;
        put(
            &target,
            &json!(
                results
                    .iter()
                    .map(|g| json!({"seed":g["seed"],"order":g["order"]}))
                    .collect::<Vec<_>>()
            ),
        )?;
        fs::remove_dir_all(dir).map_err(|e| e.to_string())
    })?;
    tasks
        .iter()
        .map(|t| Ok((t.name.clone(), rows(&folder.join(&t.name))?)))
        .collect()
}
struct Entry {
    name: String,
    policy: Value,
    scores: Vec<f64>,
}
fn ranking(data: &[Entry], repeated: bool) -> Vec<&Entry> {
    let mut v = data
        .iter()
        .filter(|e| !repeated || e.scores.len() >= 2)
        .collect::<Vec<_>>();
    v.sort_by(|a, b| mean(&b.scores).total_cmp(&mean(&a.scores)));
    v
}
pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    let o = options(
        args,
        &["--report-only"],
        &[
            "--boat",
            "--audit-games",
            "--price-games",
            "--generations",
            "--population",
            "--search-games",
            "--final-games",
        ],
    )?;
    let number = |key: &str, default: usize| -> Result<usize> {
        o.get(key).map_or(Ok(default), |v| {
            v.last()
                .unwrap()
                .parse()
                .map_err(|_| format!("invalid {key}"))
        })
    };
    let workers = number("--boat", 90)?;
    let population = number("--population", 30)?;
    let count = number("--generations", 4)?;
    if workers == 0 || population == 0 || count == 0 {
        return Err("empty ladder schedule".into());
    }
    let file = craft(cfg);
    let craft = read(&file)?;
    let s = spec("ladder");
    let out = home(cfg).join("ladder");
    let _lock = lock(&out)?;
    let report_only = o.contains_key("--report-only");
    let manifest = json!({"craftSha256":digest(&file)?,"prices":s["prices"],"tunable":s["tunable"],"seeds":{"audit":AUDIT,"price":PRICE,"search":SEARCH,"final":FINAL}});
    if !report_only {
        registration(cfg, &out, "self-play.cjs", manifest)?;
    }
    let session = if report_only {
        None
    } else {
        Some(Session::new(cfg, &out, workers, true)?)
    };
    let start = Instant::now();
    let gold_dir = out.join("gold");
    fs::create_dir_all(&gold_dir).map_err(|e| e.to_string())?;
    parallel(
        number("--audit-games", 1024)? / 16,
        simultaneous_shards(workers),
        |i| {
            let seed = AUDIT + 64 * i as u64;
            let p = gold_dir.join(format!("{seed}.json"));
            if p.is_file() {
                return Ok(());
            }
            let session = session
                .as_ref()
                .ok_or_else(|| format!("missing archived gold shard {}", p.display()))?;
            let dir = p.with_extension("work");
            let mut a = argv(&file, &file, seed, 16, &dir);
            a.push("--capture-gold".into());
            let games = session.play(&a, &dir, None, None)?;
            put(
                &p,
                &json!(
                    games
                        .iter()
                        .step_by(2)
                        .map(|g| json!({"seed":g["seed"],"goldAudit":g["goldAudit"]}))
                        .collect::<Vec<_>>()
                ),
            )?;
            fs::remove_dir_all(dir).map_err(|e| e.to_string())
        },
    )?;
    let mut prices = vec![];
    for (k, v) in s["prices"].as_object().unwrap() {
        prices.push(Task {
            name: k.clone(),
            policy: craft.clone(),
            seed: PRICE,
            games: number("--price-games", 512)?,
            flags: v
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().into())
                .collect(),
        });
    }
    let mut r = json!({"manifestSha256":digest(&out.join("manifest.json"))?,"gold":gold(&rows(&gold_dir)?)?,"prices":{}});
    for (name, games) in evaluate(
        &out.join("price"),
        &prices,
        &file,
        workers,
        session.as_ref(),
    )? {
        r["prices"][&name] = placement(&games)?;
    }
    r["stepOneSeconds"] = start.elapsed().as_secs_f64().round().into();
    put(&out.join("report.json"), &r)?;
    let mut rng = Random::new(90211);
    let bounds = &s["tunable"];
    let mut policies = (0..population)
        .map(|i| {
            (
                format!("g0-{i}"),
                mutate(
                    &craft,
                    &mut rng,
                    if i < population / 2 { 1 } else { 2 },
                    bounds,
                ),
            )
        })
        .collect::<Vec<_>>();
    let mut history: Vec<Entry> = vec![];
    for generation in 0..count {
        let prior = ranking(&history, false);
        policies.extend(
            prior
                .into_iter()
                .take(4)
                .map(|e| (e.name.clone(), e.policy.clone())),
        );
        let tasks = policies
            .iter()
            .map(|(name, policy)| {
                Ok(Task {
                    name: name.clone(),
                    policy: policy.clone(),
                    seed: SEARCH + 10000 * generation as u64,
                    games: number("--search-games", 256)?,
                    flags: vec![],
                })
            })
            .collect::<Result<Vec<_>>>()?;
        for ((name, games), (_, policy)) in evaluate(
            &out.join("search").join(format!("generation-{generation}")),
            &tasks,
            &file,
            workers,
            session.as_ref(),
        )?
        .into_iter()
        .zip(&policies)
        {
            let score = mean(&pair_scores(&games)?);
            if let Some(e) = history.iter_mut().find(|e| e.name == name) {
                e.scores.push(score)
            } else {
                history.push(Entry {
                    name,
                    policy: policy.clone(),
                    scores: vec![score],
                })
            }
        }
        let ranked = ranking(&history, false);
        let parents = ranked.iter().take(6).map(|e| &e.policy).collect::<Vec<_>>();
        policies.clear();
        for i in 0..population {
            let mut base = parents[rng.below(parents.len())].clone();
            if i % 3 == 0 {
                let other = parents[rng.below(parents.len())];
                for (k, v) in base.as_object_mut().unwrap() {
                    if rng.random() >= 0.5 {
                        *v = other.get(k).cloned().unwrap_or(json!(0));
                    }
                }
            }
            let changes = [1, 1, 2][rng.below(3)];
            policies.push((
                format!("g{}-{i}", generation + 1),
                mutate(&base, &mut rng, changes, bounds),
            ));
        }
    }
    let mut finalists = ranking(&history, true);
    if finalists.is_empty() {
        finalists = ranking(&history, false)
    }
    finalists.truncate(3);
    let tasks = finalists
        .iter()
        .map(|e| {
            Ok(Task {
                name: e.name.clone(),
                policy: e.policy.clone(),
                seed: FINAL,
                games: number("--final-games", 1024)?,
                flags: vec![],
            })
        })
        .collect::<Result<Vec<_>>>()?;
    r["search"] = json!({"candidatesTried":history.len(),"finalists":{}});
    for ((name, games), e) in
        evaluate(&out.join("final"), &tasks, &file, workers, session.as_ref())?
            .into_iter()
            .zip(finalists)
    {
        let mut changes = json!({});
        for (k, v) in e.policy.as_object().unwrap() {
            let base = craft.get(k).cloned().unwrap_or(json!(0));
            if base != *v {
                changes[k] = json!([base, v]);
            }
        }
        r["search"]["finalists"][&name] =
            json!({"searchScores":e.scores,"fresh":placement(&games)?,"changes":changes});
        put(&out.join(format!("finalist-{name}.json")), &e.policy)?;
    }
    r["seconds"] = start.elapsed().as_secs_f64().round().into();
    put(&out.join("report.json"), &r)?;
    println!("{r}");
    Ok(())
}
