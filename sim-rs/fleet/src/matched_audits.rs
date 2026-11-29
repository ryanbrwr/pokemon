//! Paired board and combat audit reports for archived mirrored lobby evaluations.
use super::{
    bootstrap,
    process::{Result, write_atomic},
};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, fs, path::Path};
const METRICS: [&str; 10] = [
    "life",
    "gold",
    "level",
    "stars",
    "tiers",
    "completedItems",
    "legendary",
    "bench",
    "countedField",
    "emptySlots",
];
fn obj(v: &Value) -> Result<&Map<String, Value>> {
    v.as_object().ok_or_else(|| "expected audit object".into())
}
fn pair(v: &Value) -> Result<&[Value]> {
    v.as_array()
        .filter(|a| a.len() == 2)
        .map(Vec::as_slice)
        .ok_or_else(|| "expected two mirrored audits".into())
}
fn num(v: &Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| "expected numeric audit metric".into())
}
fn stages(game: &Value) -> Result<BTreeMap<u32, &Value>> {
    obj(game)?
        .iter()
        .map(|(k, v)| Ok((k.parse().map_err(|_| "invalid audit stage")?, v)))
        .collect()
}
fn seats(v: Option<&Value>) -> Result<BTreeMap<u64, &Value>> {
    if let Some(v) = v {
        v.as_array()
            .ok_or("invalid pre-fight boards")?
            .iter()
            .map(|b| Ok((b["seat"].as_u64().ok_or("invalid board seat")?, b)))
            .collect()
    } else {
        Ok(BTreeMap::new())
    }
}
fn measure(v: &Value, key: &str) -> Result<f64> {
    if key == "emptySlots" {
        Ok((num(&v["capacity"])? - num(&v["countedField"])?).max(0.))
    } else {
        num(&v[key])
    }
}
#[derive(Default)]
struct BoardStats {
    alive: [usize; 2],
    both: usize,
    metrics: [[f64; 3]; 10],
}
pub fn boards(a: &Value, b: &Value, opening: i64) -> Result<Value> {
    if a["opponentSha256"].as_str().is_none() || a["opponentSha256"] != b["opponentSha256"] {
        return Err("audits used different scripted opponents".into());
    }
    let (left, right) = (
        obj(&a["preFightBoardsByPair"])?,
        obj(&b["preFightBoardsByPair"])?,
    );
    if left.len() != right.len() {
        return Err("different mirrored seeds".into());
    }
    let key = opening.to_string();
    let mut data = BTreeMap::<u32, BoardStats>::new();
    for (seed, first) in left {
        let second = right.get(seed).ok_or("different mirrored seeds")?;
        let hashes_a = pair(&a["prefixHashesByPair"][seed])?;
        let hashes_b = pair(&b["prefixHashesByPair"][seed])?;
        for (i, (game_a, game_b)) in pair(first)?.iter().zip(pair(second)?).enumerate() {
            let hash = &hashes_a[i][&key];
            if hash.as_str().is_none_or(str::is_empty) || hash != &hashes_b[i][&key] {
                return Err(format!("opening differs at seed {seed}, mirror {i}"));
            }
            let (a, b) = (stages(game_a)?, stages(game_b)?);
            let keys: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).copied().collect();
            for stage in keys {
                let (a, b) = (seats(a.get(&stage).copied())?, seats(b.get(&stage).copied())?);
                let total = data.entry(stage).or_default();
                total.alive[0] += a.len();
                total.alive[1] += b.len();
                for (seat, x) in a {
                    if let Some(y) = b.get(&seat) {
                        total.both += 1;
                        for (sum, key) in total.metrics.iter_mut().zip(METRICS) {
                            let (l, r) = (measure(x, key)?, measure(y, key)?);
                            sum[0] += l;
                            sum[1] += r;
                            sum[2] += l - r;
                        }
                    }
                }
            }
        }
    }
    let mut result = Map::new();
    for (stage, d) in data {
        let mut metrics = Map::new();
        if d.both > 0 {
            let n = d.both as f64;
            for (key, [l, r, delta]) in METRICS.into_iter().zip(d.metrics) {
                metrics.insert(
                    key.into(),
                    json!({"takeover":l/n,"control":r/n,"difference":delta/n}),
                );
            }
        }
        result.insert(stage.to_string(),json!({"takeoverSeatsAlive":d.alive[0],"controlSeatsAlive":d.alive[1],"bothAliveSeats":d.both,"metrics":metrics}));
    }
    Ok(json!({"games":a["games"],"openingStage":opening,"stages":result}))
}
type Counts = [u64; 3];
fn counts(v: &Value, seeds: &[u64], from: i64, through: Option<i64>) -> Result<Vec<Counts>> {
    seeds
        .iter()
        .map(|k| {
            let mut sums = [0; 3];
            for (st, rows) in obj(&v["opponentRoundsByPair"][k.to_string()])? {
                let st = st.parse::<i64>().map_err(|_| "invalid combat stage")?;
                if st >= from && through.is_none_or(|hi| st <= hi) {
                    for (outcome, n) in obj(rows)? {
                        let n = n.as_u64().ok_or("invalid outcome count")?;
                        sums[2] += n;
                        if outcome == "WIN" {
                            sums[0] += n
                        }
                        if outcome == "DRAW" {
                            sums[1] += n
                        }
                    }
                }
            }
            Ok(sums)
        })
        .collect()
}
fn ratio([wins, draws, total]: Counts) -> Option<f64> {
    (total > 0).then(|| (wins as f64 + draws as f64 * 0.5) / total as f64)
}
fn add(a: &mut Counts, b: Counts) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += y;
    }
}
fn identical(a: &Value, b: &Value, k: &str, default: f64) -> bool {
    a.get(k).and_then(Value::as_f64).unwrap_or(default)
        == b.get(k).and_then(Value::as_f64).unwrap_or(default)
}
pub fn rounds(a: &Value, b: &Value, early: i64, late: i64, ablation: bool) -> Result<Value> {
    let fields = [
        "opponentSha256",
        "actionInterfaceSha256",
        "firstSeed",
        "games",
        "controlBestWithinKind",
        "challengerStartStage",
        "challengerLastStage",
    ];
    let checkpoint = a["checkpointSha256"] == b["checkpointSha256"];
    let same = [
        a["bestWithinKind"] == b["bestWithinKind"],
        identical(a, b, "challengerKindTemperature", 1.),
        identical(a, b, "challengerTargetTemperature", 1.),
        identical(a, b, "challengerGreedyTargetMix", 0.),
        identical(a, b, "challengerPrepReversalPenalty", 0.),
        identical(a, b, "challengerPrepStateRevisitPenalty", 0.),
        a["optionResidual"] == b["optionResidual"],
    ];
    let allowed = if ablation {
        checkpoint && same.iter().filter(|v| !**v).count() == 1
    } else {
        same[0] && same[2..].iter().all(|v| *v) && !(checkpoint && same[1])
    };
    let left = obj(&a["opponentRoundsByPair"])?;
    let right = obj(&b["opponentRoundsByPair"])?;
    if !allowed
        || fields.iter().any(|k| a[k] != b[k])
        || a["scriptedControl"] != true
        || b["scriptedControl"] != true
        || !identical(a, b, "scriptedParticipation", 1.)
        || left.len() != right.len()
        || left.keys().any(|k| !right.contains_key(k))
        || left.len() < 2
        || a["games"].as_u64() != Some(left.len() as u64 * 2)
    {
        return Err("Craft audits require matched mirrored seeds and an isolated checkpoint or decoder change".into());
    }
    let mut seeds: Vec<u64> = left
        .keys()
        .map(|k| k.parse().map_err(|_| "invalid mirror seed"))
        .collect::<std::result::Result<_, _>>()?;
    seeds.sort_unstable();
    let n = seeds.len();
    let points = |report: &Value| -> Result<Vec<f64>> {
        let p = obj(&report["pairScores"])?;
        if p.len() != n {
            return Err("incomplete placement scores".into());
        }
        seeds
            .iter()
            .map(|s| {
                p.get(&s.to_string())
                    .and_then(Value::as_f64)
                    .filter(|n| (0.0..=1.).contains(n))
                    .ok_or_else(|| "invalid placement score".into())
            })
            .collect()
    };
    let (x, y) = (points(a)?, points(b)?);
    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (first, second) = (avg(&x), avg(&y));
    let delta = x.iter().zip(y).map(|(x, y)| x - y).collect::<Vec<_>>();
    let boot = bootstrap::means(&delta, 246031, 10000);
    let mut result = json!({"gamesPerArm":n*2,"opponentSha256":a["opponentSha256"],"placementScore":{"challenger":first,"control":second,"difference":first-second,"interval95":[boot[250],boot[9750]],"lobbyWins":[a["challengerPlacements"][0],b["challengerPlacements"][0]]}});
    for (label, start, end) in [
        ("earlyRounds", 1, Some(early)),
        ("lateRounds", late, None),
        ("allRounds", 1, None),
    ] {
        let (x, y) = (
            counts(a, &seeds, start, end)?,
            counts(b, &seeds, start, end)?,
        );
        let total = |v: &[Counts]| {
            v.iter().fold([0; 3], |mut a, &b| {
                add(&mut a, b);
                a
            })
        };
        let (l, r) = (total(&x), total(&y));
        let (Some(one), Some(two)) = (ratio(l), ratio(r)) else {
            if label == "lateRounds" {
                continue;
            }
            return Err("both arms need direct rounds in requested stage range".into());
        };
        let mut rng = bootstrap::Random::new(246031);
        let mut draws = Vec::with_capacity(10000);
        for _ in 0..10000 {
            let (mut l, mut r) = ([0; 3], [0; 3]);
            for _ in 0..n {
                let i = (rng.random() * n as f64) as usize;
                add(&mut l, x[i]);
                add(&mut r, y[i]);
            }
            if let (Some(one), Some(two)) = (ratio(l), ratio(r)) {
                draws.push(one - two)
            }
        }
        draws.sort_unstable_by(f64::total_cmp);
        if draws.is_empty() {
            return Err("no paired direct-round bootstrap samples".into());
        }
        result[label] = json!({"fromStage":start,"throughStage":end,"challenger":one,"control":two,"difference":one-two,"directRounds":[l[2],r[2]],"interval95":[draws[draws.len()/40],draws[draws.len()*39/40]]});
    }
    Ok(result)
}
pub fn cli(op: &str, args: &[String]) -> Result<()> {
    let mut files = vec![];
    let (mut opening, mut early, mut late, mut ablation) = (None, 13, 21, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (k, v) = a
            .split_once('=')
            .map_or((a.as_str(), None), |(k, v)| (k, Some(v)));
        match k {
            "--opening-stage" | "--early-stage" | "--late-stage" => {
                let num = v
                    .or_else(|| it.next().map(String::as_str))
                    .ok_or("missing stage")?
                    .parse()
                    .map_err(|_| "invalid stage")?;
                match k {
                    "--opening-stage" => opening = Some(num),
                    "--early-stage" => early = num,
                    _ => late = num,
                }
            }
            "--decoder-ablation" => ablation = true,
            p if !p.starts_with('-') => files.push(p),
            _ => return Err(format!("unknown audit option {a}")),
        }
    }
    if files.len() != 3 {
        return Err("specify two report paths and one output path".into());
    }
    let read = |f: &str| -> Result<Value> {
        serde_json::from_slice(&fs::read(f).map_err(|e| format!("{f}: {e}"))?)
            .map_err(|e| e.to_string())
    };
    let (a, b) = (read(files[0])?, read(files[1])?);
    let result = if op == "compare-board-audits" {
        boards(&a, &b, opening.ok_or("missing --opening-stage")?)?
    } else {
        if !(1..=60).contains(&late) {
            return Err("late stage must be from 1 to 60".into());
        }
        rounds(&a, &b, early, late, ablation)?
    };
    let mut bytes = serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_atomic(Path::new(files[2]), &bytes)?;
    if op == "compare-round-audits" {
        print!("{}", String::from_utf8(bytes).unwrap());
    }
    Ok(())
}
