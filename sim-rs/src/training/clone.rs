//! Behaviour cloning: fit any learner checkpoint to Craft's labelled choices in the learner's own menus.
//!
//!   pac-train --fit-clone INIT.json OUT.json [--epochs=8] [--rate=0.003] [--batch=4096] [--holdout=0.1]
//!       [--threads=N] [--max-decisions=N] [--sample=1] SHARD.jsonl.gz...
//!
//! Inputs are the per-game gzip members the worker writes with --capture-craft-clone, concatenated per shard:
//! {"seed":S,"decision":{...}} lines (Decision fields plus seat, source and a one-hot `actorTarget`) and one
//! {"seed":S,"outcome":{"places":[..],"fights":[..]}} line per game. The critic is fitted to the final place. The gradient is the trainer's own supervised actor-target gradient
//! (`train` with `actorTarget`), so every head the checkpoint has is fitted the way RL updates it; this file
//! only adds minibatches, Adam, a held-out split by game and per-kind accuracy. The output keeps the input's
//! shape and flags, so it loads anywhere the input checkpoint loads.
use super::*;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

/// One labelled menu, kept deflate-compressed: millions of menus averaging about 200 options do not fit in memory
/// as parsed decisions, so each step inflates only its own minibatch.
struct Labelled {
    packed: Vec<u8>,
    kind: String,
    source: String,
    /// Value target from the seat's final place, (4.5 - place) / 3.5, as the trainer scores placement.
    value: Option<f64>,
}
impl Labelled {
    fn decision(&self) -> Result<Decision, String> {
        let mut text = vec![];
        std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(&self.packed[..]), &mut text)
            .map_err(|e| e.to_string())?;
        serde_json::from_slice(&text).map_err(|e| e.to_string())
    }
}
fn pack(d: &Value) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::fast());
    z.write_all(&serde_json::to_vec(d).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    z.finish().map_err(|e| e.to_string())
}

fn load(path: &Path, holdout: f64, sample: f64) -> Result<(Vec<Labelled>, Vec<Labelled>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Shards are concatenated per-game gzip members.
    let reader = BufReader::with_capacity(1 << 20, flate2::read::MultiGzDecoder::new(file));
    let mut items = vec![];
    let mut places = std::collections::HashMap::<i64, Vec<f64>>::new();
    let unit = |key: u64| (key.wrapping_mul(0x94d0_49bb_1331_11eb) >> 11) as f64 / (1u64 << 53) as f64;
    for (n, line) in reader.lines().enumerate() {
        let line = line.map_err(|e| format!("{}: {e}", path.display()))?;
        if line.is_empty() || !line.starts_with(r#"{"seed""#) {
            continue;
        }
        let mut row: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        let seed = row["seed"].as_i64().ok_or("missing seed")?;
        if let Some(o) = row.get("outcome") {
            places.insert(seed, o["places"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect());
            continue;
        }
        // Subsample decisions, not games, so every game still contributes.
        if sample < 1. && unit((seed as u64) ^ (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)) >= sample {
            continue;
        }
        let d = &mut row["decision"];
        let source = d["source"].as_str().unwrap_or("craft").to_string();
        let seat = d["seat"].as_u64().unwrap_or(99) as usize;
        let chosen = d["chosen"].as_u64().unwrap_or(u64::MAX) as usize;
        let Some(kind) = d["options"]
            .as_array()
            .filter(|o| o.len() >= 2)
            .and_then(|o| o.get(chosen))
            .and_then(|o| o["kind"].as_str())
        else {
            continue;
        };
        let kind = kind.to_string();
        if let Some(m) = d.as_object_mut() {
            for k in ["seat", "source", "nextFights", "place"] {
                m.remove(k);
            }
        }
        items.push((seed, seat, Labelled { packed: pack(d)?, kind, source, value: None }));
    }
    let (mut train, mut held) = (vec![], vec![]);
    for (seed, seat, mut item) in items {
        // Value target as the trainer scores placement: (4.5 - place) / 3.5.
        item.value = places.get(&seed).and_then(|p| p.get(seat)).filter(|p| **p >= 1.).map(|p| (4.5 - p) / 3.5);
        // A stable split by game, so held-out menus come from games the fit never saw.
        if unit((seed as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)) < holdout { held.push(item) } else { train.push(item) }
    }
    Ok((train, held))
}

/// Parameters the gradient covers, flattened in a fixed order.
fn keys(gradient: &Value) -> Vec<&'static str> {
    ["encoder", "actor", "identity", "steering"]
        .into_iter()
        .chain(HEADS)
        .filter(|k| gradient.get(*k).is_some() && *k != "optionReadout")
        .chain(["critic"])
        .collect()
}
fn flatten(v: &Value, out: &mut Vec<f64>) {
    match v {
        Value::Number(n) => out.push(n.as_f64().unwrap_or(0.)),
        Value::Array(a) => a.iter().for_each(|x| flatten(x, out)),
        Value::Object(m) => m.values().for_each(|x| flatten(x, out)),
        _ => {}
    }
}
fn unflatten(v: &mut Value, values: &mut impl Iterator<Item = f64>) {
    match v {
        Value::Number(_) => *v = json!(values.next().unwrap()),
        Value::Array(a) => a.iter_mut().for_each(|x| unflatten(x, values)),
        Value::Object(m) => m.values_mut().for_each(|x| unflatten(x, values)),
        _ => {}
    }
}

#[derive(Default, Clone)]
struct Tally {
    n: f64,
    nll: f64,
    top_kind: f64,
    kind_mass: f64,
    top_target: f64,
    exact: f64,
    valued: f64,
    value_se: f64,
}
impl Tally {
    fn add(&mut self, o: &Tally) {
        self.n += o.n;
        self.nll += o.nll;
        self.top_kind += o.top_kind;
        self.kind_mass += o.kind_mass;
        self.top_target += o.top_target;
        self.exact += o.exact;
        self.valued += o.valued;
        self.value_se += o.value_se;
    }
    fn report(&self) -> Value {
        let n = self.n.max(1.);
        json!({"n":self.n,"nll":self.nll/n,"topKind":self.top_kind/n,"kindMass":self.kind_mass/n,
            "targetWithinKind":self.top_target/n,"bestWithinKindExact":self.exact/n,
            "valueMse":self.value_se/self.valued.max(1.)})
    }
}
/// Accuracy as the arena decodes: a kind is sampled from the kind masses, then the best row within it is played.
fn score(m: &Learner, items: &[Labelled]) -> Result<std::collections::BTreeMap<String, Tally>, String> {
    let mut out = std::collections::BTreeMap::<String, Tally>::new();
    for it in items {
        let decision = it.decision()?;
        let d = &decision;
        let extra = d.critic_input.as_deref().unwrap_or_default();
        let menu = m.build_menu(&d.state, &d.options, extra, 1., 0., d.stage.unwrap_or(0), super::policy::JointRows::Steering, None)?;
        let rows = &menu.rows;
        let mut mass = [0.; 16];
        for r in rows {
            mass[r.kind] += r.probability;
        }
        let k = rows[d.chosen].kind;
        let top = (0..16).fold(rows[0].kind, |b, i| if mass[i] > mass[b] { i } else { b });
        let best = (0..rows.len())
            .filter(|&i| rows[i].kind == k)
            .fold(d.chosen, |b, i| if rows[i].probability > rows[b].probability { i } else { b });
        let t = Tally {
            n: 1.,
            nll: -crate::js::log(rows[d.chosen].probability.max(1e-12)),
            top_kind: f64::from(top == k),
            kind_mass: mass[k],
            top_target: f64::from(best == d.chosen),
            exact: mass[k] * f64::from(best == d.chosen),
            valued: f64::from(it.value.is_some()),
            value_se: it.value.map_or(0., |t| (t - crate::js::tanh(super::policy::dot(&menu.value_features, &m.critic))).powi(2)),
        };
        for key in [
            "all".to_string(),
            format!("kind/{}", it.kind),
            format!("source/{}", it.source),
            format!("phase/{}", d.state.get(16).copied().unwrap_or(0.)),
        ] {
            out.entry(key).or_default().add(&t);
        }
    }
    Ok(out)
}
fn parallel_score(m: &Learner, items: &[Labelled], threads: usize) -> Result<Value, String> {
    let chunk = items.len().div_ceil(threads).max(1);
    let parts = std::thread::scope(|scope| {
        let jobs: Vec<_> = items.chunks(chunk).map(|c| scope.spawn(move || score(m, c))).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect::<Result<Vec<_>, _>>()
    })?;
    let mut total = std::collections::BTreeMap::<String, Tally>::new();
    for p in parts {
        for (k, t) in p {
            total.entry(k).or_default().add(&t);
        }
    }
    Ok(Value::Object(total.into_iter().map(|(k, t)| (k, t.report())).collect()))
}

/// Gradient of the negative half squared error of the placement critic, the critic weights only.
fn critic_gradient(m: &Learner, ds: &[Decision], values: &[Option<f64>]) -> Result<Vec<f64>, String> {
    let mut g = vec![0.; m.critic.len()];
    for (d, t) in ds.iter().zip(values) {
        let Some(t) = t else { continue };
        let f = m.placement_features(&d.state, d.critic_input.as_deref().unwrap_or_default())?;
        let v = crate::js::tanh(super::policy::dot(&f, &m.critic));
        accumulate_into(&mut g, &f, (t - v) * (1. - v * v));
    }
    Ok(g)
}
fn accumulate_into(g: &mut [f64], x: &[f64], w: f64) {
    for (a, b) in g.iter_mut().zip(x) {
        *a += w * b;
    }
}
pub fn clone_cli(args: &[String]) -> Result<Value, String> {
    let (mut epochs, mut rate, mut batch, mut holdout, mut limit) = (8usize, 0.003, 4096usize, 0.1, usize::MAX);
    let mut threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut paths = vec![];
    let mut sample = 1.;
    let mut kind_weights = std::collections::HashMap::<String, f64>::new();
    for a in args {
        let (k, v) = a.split_once('=').unwrap_or((a, ""));
        let bad = |_: std::num::ParseIntError| format!("invalid {k}");
        let badf = |_: std::num::ParseFloatError| format!("invalid {k}");
        match k {
            "--epochs" => epochs = v.parse().map_err(bad)?,
            "--rate" => rate = v.parse().map_err(badf)?,
            "--batch" => batch = v.parse().map_err(bad)?,
            "--holdout" => holdout = v.parse().map_err(badf)?,
            "--threads" => threads = v.parse().map_err(bad)?,
            "--max-decisions" => limit = v.parse().map_err(bad)?,
            "--sample" => sample = v.parse().map_err(badf)?,
            // Per-kind fit weights by the kind of Craft's choice, e.g. --kind-weight=sell:3,buy:2,town:2.
            "--kind-weight" => {
                for pair in v.split(',') {
                    let (kind, w) = pair.split_once(':').ok_or("use --kind-weight=KIND:W,...")?;
                    kind_weights.insert(kind.to_string(), w.parse().map_err(badf)?);
                }
            }
            _ if k.starts_with("--") => return Err(format!("unknown clone option {a}")),
            _ => paths.push(a.clone()),
        }
    }
    if paths.len() < 3 || epochs == 0 || batch == 0 || !(0.0..0.9).contains(&holdout) || threads == 0 {
        return Err("usage: pac-train --fit-clone INIT.json OUT.json [options] DATA.jsonl.gz...".into());
    }
    let init = Learner::load(Path::new(&paths[0]))?;
    let out = PathBuf::from(&paths[1]);
    let files = &paths[2..];
    let loaded = std::thread::scope(|scope| {
        let jobs: Vec<_> = files
            .iter()
            .map(|p| scope.spawn(move || load(Path::new(p), holdout, sample)))
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect::<Result<Vec<_>, _>>()
    })?;
    let (mut train_set, mut held): (Vec<Labelled>, Vec<Labelled>) = (vec![], vec![]);
    for (t, h) in loaded {
        train_set.extend(t);
        held.extend(h);
    }
    let mut rng = crate::js::Rng::new(1_234_567);
    for i in (1..train_set.len()).rev() {
        train_set.swap(i, (rng.next() * (i + 1) as f64) as usize % (i + 1));
    }
    train_set.truncate(limit);
    if train_set.is_empty() {
        return Err("no labelled decisions".into());
    }
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for it in &train_set {
        *counts.entry(it.kind.clone()).or_default() += 1;
    }
    // Fixed shards of one minibatch slice each; an epoch visits minibatches in a fresh order.
    let shard = batch.div_ceil(threads).max(1);
    let episodes: Vec<Vec<usize>> =
        (0..train_set.len()).collect::<Vec<_>>().chunks(shard).map(<[usize]>::to_vec).collect();
    let mut held_sample: Vec<Labelled> = vec![];
    let stride = (held.len() / 40_000).max(1);
    for (i, it) in held.into_iter().enumerate() {
        if i % stride == 0 {
            held_sample.push(it);
        }
    }
    let held = held_sample;
    let options = TrainOptions { capture_gradient: true, ..Default::default() };
    let mut model = init.clone();
    let probe = empty_gradient(&model)?;
    let names = keys(&probe);
    let mut theta = vec![];
    for k in &names {
        flatten(&model.document[*k], &mut theta);
    }
    let (mut m1, mut m2) = (vec![0.; theta.len()], vec![0.; theta.len()]);
    let (b1, b2, eps) = (0.9f64, 0.999f64, 1e-8);
    let mut step = 0;
    let steps = epochs * episodes.len().div_ceil(threads);
    let mut history = vec![];
    let initial = parallel_score(&model, &held, threads)?;
    let (mut best, mut best_nll) = (model.document.clone(), initial["all"]["nll"].as_f64().unwrap_or(f64::MAX));
    let started = std::time::Instant::now();
    for epoch in 0..epochs {
        let mut order: Vec<usize> = (0..episodes.len()).collect();
        for i in (1..order.len()).rev() {
            order.swap(i, (rng.next() * (i + 1) as f64) as usize % (i + 1));
        }
        for group in order.chunks(threads) {
            let parts = std::thread::scope(|scope| {
                let jobs: Vec<_> = group
                    .iter()
                    .map(|&i| {
                        let (model, items, options, set, weights) =
                            (&model, &episodes[i], &options, &train_set, &kind_weights);
                        scope.spawn(move || {
                            let episode = Episode {
                                decisions: items
                                    .iter()
                                    .map(|&j| {
                                        let mut d = set[j].decision()?;
                                        d.target_weight = weights.get(&set[j].kind).copied();
                                        Ok::<_, String>(d)
                                    })
                                    .collect::<Result<_, _>>()?,
                                ..Default::default()
                            };
                            let values: Vec<_> = items.iter().map(|&j| set[j].value).collect();
                            let mut report = train(model, std::slice::from_ref(&episode), options)?;
                            report["criticGradient"] = json!(critic_gradient(model, &episode.decisions, &values)?);
                            Ok::<_, String>(report)
                        })
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().unwrap()).collect::<Result<Vec<_>, _>>()
            })?;
            let mut g = vec![0.; theta.len()];
            let mut weight = 0.;
            for p in &parts {
                let gradient = &p["gradientBatch"]["gradient"];
                let mut flat = Vec::with_capacity(theta.len());
                for k in &names {
                    flatten(&gradient[*k], &mut flat);
                }
                if flat.len() != theta.len() {
                    return Err("gradient shape differs from the checkpoint".into());
                }
                let critic: Vec<f64> = serde_json::from_value(p["criticGradient"].clone()).map_err(|e| e.to_string())?;
                let start = flat.len() - critic.len();
                flat[start..].copy_from_slice(&critic);
                for (a, b) in g.iter_mut().zip(&flat) {
                    *a += b;
                }
                weight += p["gradientBatch"]["weight"].as_f64().unwrap_or(0.);
            }
            step += 1;
            // Cosine decay to a tenth of the rate.
            let lr = rate * (0.1 + 0.9 * 0.5 * (1. + (std::f64::consts::PI * step as f64 / steps as f64).cos()));
            let (c1, c2) = (1. - b1.powi(step as i32), 1. - b2.powi(step as i32));
            for i in 0..theta.len() {
                // The trainer's gradient points uphill on log-likelihood.
                let gi = g[i] / weight.max(1.);
                if gi == 0. && m1[i] == 0. {
                    continue;
                }
                m1[i] = b1 * m1[i] + (1. - b1) * gi;
                m2[i] = b2 * m2[i] + (1. - b2) * gi * gi;
                theta[i] = (theta[i] + lr * (m1[i] / c1) / ((m2[i] / c2).sqrt() + eps)).clamp(-5., 5.);
            }
            let mut doc = model.document.clone();
            let mut values = theta.iter().copied();
            for k in &names {
                unflatten(&mut doc[*k], &mut values);
            }
            model = Learner::from_value(doc)?;
        }
        let held_report = parallel_score(&model, &held, threads)?;
        let nll = held_report["all"]["nll"].as_f64().unwrap_or(f64::MAX);
        let row = json!({"epoch":epoch+1,"seconds":started.elapsed().as_secs(),"heldOut":held_report["all"]});
        eprintln!("{}", row);
        history.push(row);
        if nll < best_nll {
            best_nll = nll;
            best = model.document.clone();
        }
    }
    let mut best = best;
    best["updates"] = json!(init.document["updates"].as_u64().unwrap_or(0) + 1);
    let final_model = Learner::from_value(best.clone())?;
    write_checkpoint(&out, &best)?;
    Ok(json!({"checkpoint":out.display().to_string(),"checkpointHash":checkpoint_digest(&best)?,
        "trainDecisions":train_set.len(),"heldOutDecisions":held.len(),
        "trainKinds":counts,"initial":initial["all"],"epochs":history,
        "heldOut":parallel_score(&final_model, &held, threads)?}))
}
