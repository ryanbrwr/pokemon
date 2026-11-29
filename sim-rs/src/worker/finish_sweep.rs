//! Paired combat scores for captured policy boards and public final compositions.
use super::anchors;
use crate::{
    data::data,
    enums::{Item, Pkm},
    models::player::Side,
    training::write_checkpoint,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    policies: Vec<Policy>,
    bands: Vec<Band>,
    stages: Vec<u32>,
    seed_replicates: usize,
}
#[derive(Deserialize)]
struct Policy {
    name: String,
    captures: Vec<String>,
}
#[derive(Deserialize)]
struct Band {
    name: String,
    file: String,
    min: f64,
    max: f64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capture {
    seed: i64,
    boards: Vec<(u32, Vec<Side>)>,
    codex_stages: Vec<u32>,
}
struct Source {
    policy: usize,
    seed: i64,
    stage: u32,
    side: Side,
}
type Key = (usize, usize, u32, i64);
#[derive(Default, Copy, Clone)]
struct Row {
    wins: u64,
    losses: u64,
    draws: u64,
    errors: u64,
}
impl Row {
    fn add(&mut self, r: Self) {
        self.wins += r.wins;
        self.losses += r.losses;
        self.draws += r.draws;
        self.errors += r.errors;
    }
    fn summarize(&self, mut result: Value) -> Value {
        let bouts = self.wins + self.draws + self.losses;
        result.as_object_mut().unwrap().extend(json!({"wins":self.wins,"losses":self.losses,"draws":self.draws,"errors":self.errors,"bouts":bouts,"score":(bouts>0).then(|| (self.wins as f64+0.5*self.draws as f64)/bouts as f64)}).as_object().unwrap().clone());
        result
    }
}
fn read<T: DeserializeOwned>(p: &str) -> Result<T, String> {
    let bytes = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{p}: {e}"))
}
fn lineups(band: &Band) -> Result<Vec<Side>, String> {
    let records: Vec<Value> = read(&band.file)?;
    let mut boards = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let Some(elo) = record["elo"]
            .as_f64()
            .filter(|v| (band.min..=band.max).contains(v))
        else {
            continue;
        };
        let Some(units) = record["units"]
            .as_array()
            .filter(|v| (5..=10).contains(&v.len()))
        else {
            continue;
        };
        let Some(mut placed) = units
            .iter()
            .enumerate()
            .map(|(id, v)| {
                let name = Pkm::parse(v["name"].as_str()?)?;
                if v["items"]
                    .as_array()?
                    .iter()
                    .any(|i| i.as_str().and_then(Item::parse).is_none())
                {
                    return None;
                }
                Some((id, &data().units[&name], v.clone()))
            })
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        placed.sort_by(|a, b| b.1.max_hp.total_cmp(&a.1.max_hp));
        let mut count = [0usize; 4];
        let units = placed
            .into_iter()
            .map(|(id, model, mut v)| {
                let row = if model.range <= 1. { 3 } else { 1 };
                let offset = count[row];
                count[row] += 1;
                v["id"] = json!(id.to_string());
                v["x"] = json!([3, 4, 2, 5, 1, 6, 0, 7][offset % 8]);
                v["y"] = json!(if offset < 8 { row } else { 2 });
                v
            })
            .collect::<Vec<_>>();
        boards.push(serde_json::from_value(json!({"name":format!("{} public lineup {}",band.name,index+1),"elo":elo,"level":units.len(),"units":units})).map_err(|e|e.to_string())?);
    }
    if boards.is_empty() {
        return Err("An anchor band has no usable lineups".into());
    }
    Ok(boards)
}
fn distinct<T: std::hash::Hash + Eq>(it: impl Iterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    for x in it {
        if !seen.insert(x) {
            return false;
        }
    }
    true
}
pub fn run(args: &[String]) -> Result<Value, String> {
    let workers: usize = args
        .get(2)
        .map(String::as_str)
        .unwrap_or("8")
        .parse()
        .unwrap_or(0);
    if !(2..=3).contains(&args.len()) || !(1..=24).contains(&workers) {
        return Err("Usage: finish-sweep MANIFEST.json RESULT.json [workers, 1..24]".into());
    }
    let m: Manifest = read(&args[0])?;
    if m.seed_replicates == 0
        || m.policies.is_empty()
        || m.bands.is_empty()
        || m.stages.is_empty()
        || !distinct(m.stages.iter())
        || !distinct(m.policies.iter().map(|p| &p.name))
        || !distinct(m.bands.iter().map(|b| &b.name))
    {
        return Err("Invalid sweep manifest".into());
    }
    let mut targets = Vec::new();
    let mut band_meta = Vec::new();
    for (b, band) in m.bands.iter().enumerate() {
        let boards = lineups(band)?;
        let elos = boards.iter().filter_map(|s| s.elo);
        band_meta.push(json!({"band":band.name,"boards":boards.len(),"recordedElo":[elos.clone().fold(f64::INFINITY,f64::min),elos.fold(f64::NEG_INFINITY,f64::max)]}));
        targets.extend(boards.into_iter().map(|s| (b, s)));
    }
    let mut source = Vec::new();
    let mut source_meta = Vec::new();
    for (p, policy) in m.policies.iter().enumerate() {
        let mut seeds = Vec::new();
        let mut codex = Vec::new();
        let mut stages = json!({});
        for stage in &m.stages {
            stages[stage.to_string()] = json!(0)
        }
        for path in &policy.captures {
            let cap: Capture = read(path)?;
            seeds.push(cap.seed);
            codex.push(cap.codex_stages);
            for (stage, sides) in cap.boards {
                if m.stages.contains(&stage) {
                    let slot = &mut stages[stage.to_string()];
                    *slot = json!(slot.as_u64().unwrap() + sides.len() as u64);
                    source.extend(sides.into_iter().map(|side| Source {
                        policy: p,
                        seed: cap.seed,
                        stage,
                        side,
                    }));
                }
            }
        }
        if seeds.is_empty() || !distinct(seeds.iter()) {
            return Err(format!(
                "Missing or duplicate lobby seed for {}",
                policy.name
            ));
        }
        source_meta.push(
            json!({"policy":policy.name,"seeds":seeds,"codexStages":codex,"boardsAtStages":stages}),
        );
    }
    if source.is_empty() {
        return Err("No policy boards at requested stages".into());
    }
    let mut assigned = HashMap::new();
    let mut tasks = vec![Vec::new(); workers];
    let mut distributed = 0;
    for (i, s) in source.iter().enumerate() {
        for j in 0..targets.len() {
            for rep in 0..m.seed_replicates {
                let next = 486023153 + assigned.len() as i32;
                let seed = *assigned
                    .entry((s.seed, s.stage, &s.side.name, j, rep))
                    .or_insert(next);
                tasks[distributed % workers].push((i, j, seed));
                distributed += 1;
            }
        }
    }
    let expected = distributed * 2;
    println!(
        "{}",
        json!({"status":"scheduled","bouts":expected,"workers":workers,"seedReplicates":m.seed_replicates})
    );
    let mut rows = BTreeMap::<Key, Row>::new();
    let mut errors = Vec::new();
    let mut done = 0;
    std::thread::scope(|scope| {
        let threads = tasks
            .iter()
            .filter(|t| !t.is_empty())
            .map(|batch| {
                let source = &source;
                let targets = &targets;
                scope.spawn(move || {
                    let mut rows = BTreeMap::<Key, Row>::new();
                    let mut errors = vec![];
                    for &(i, j, seed) in batch {
                        let s = &source[i];
                        let (b, anchor) = &targets[j];
                        let row = rows.entry((s.policy, *b, s.stage, s.seed)).or_default();
                        for red in [false, true] {
                            match anchors::fight(&s.side, anchor, s.stage, seed, red, None) {
                                Some(t) if t.win => row.wins += 1,
                                Some(t) if t.draw => row.draws += 1,
                                Some(_) => row.losses += 1,
                                None => {
                                    row.errors += 1;
                                    if errors.len() < 5 {
                                        errors.push("Unsupported combat operation".to_owned())
                                    }
                                }
                            }
                        }
                    }
                    (rows, errors, batch.len() * 2)
                })
            })
            .collect::<Vec<_>>();
        for thread in threads {
            let (batch, examples, n) = thread
                .join()
                .map_err(|_| "Finish sweep worker exited without results")?;
            for (key, r) in batch {
                rows.entry(key).or_default().add(r)
            }
            for e in examples {
                if !errors.contains(&e) {
                    errors.push(e)
                }
            }
            done += n;
            println!(
                "{}",
                json!({"status":"completed","scheduledBoutsFinished":done,"expected":expected})
            );
        }
        Ok::<_, String>(())
    })?;
    let mut observations = rows
        .iter()
        .map(|(&(p, b, stage, seed), r)| {
            let pn = &m.policies[p].name;
            let bn = &m.bands[b].name;
            (
                json!([pn, bn, stage, seed]).to_string(),
                r.summarize(json!({"policy":pn,"band":bn,"stage":stage,"sourceLobbySeed":seed})),
            )
        })
        .collect::<Vec<_>>();
    observations.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    let observations = observations.into_iter().map(|(_, v)| v).collect::<Vec<_>>();
    let mut global = Row::default();
    let mut metrics = vec![];
    for (p, policy) in m.policies.iter().enumerate() {
        for (b, band) in m.bands.iter().enumerate() {
            let mut total = Row::default();
            let mut stages = vec![];
            for &stage in &m.stages {
                let mut r = Row::default();
                for (&(rp, rb, rs, _), row) in &rows {
                    if (rp, rb, rs) == (p, b, stage) {
                        r.add(*row)
                    }
                }
                total.add(r);
                stages.push(r.summarize(json!({"stage":stage})));
            }
            global.add(total);
            let mut report = total.summarize(json!({"policy":policy.name,"band":band.name}));
            report["stages"] = json!(stages);
            metrics.push(report);
        }
    }
    let mut result=global.summarize(json!({"methodology":"Each simulated bout pairs a policy board captured from a full local lobby with a public human final composition under the local combat engine. Missing human positioning is reconstructed with melee front and ranged back. Stage 28 includes surviving bots only. Reusing bot and human lineups makes bout results correlated. The measured combat score cannot validate full-match Elo.","anchors":band_meta,"sourcePolicies":source_meta,"seedReplicates":m.seed_replicates,"orientations":2,"matchedRandomSeeds":assigned.len(),"expectedBouts":expected}));
    result["metrics"] = json!(metrics);
    result["perSourceLobby"] = json!(observations);
    result["errorExamples"] = json!(errors);
    write_checkpoint(Path::new(&args[1]), &result)?;
    Ok(
        json!({"status":"finished","output":args[1],"bouts":result["bouts"],"errors":result["errors"],"metrics":metrics}),
    )
}
