//! Matched-future policy fitting and held-out preference audit from self-play.ts and search-tape.ts.
use super::*;
use std::collections::{HashMap, HashSet};
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tape {
    version: u32,
    checkpoint_hash: String,
    root_hash: String,
    stage: u32,
    state: Vec<f64>,
    options: Vec<ActionOption>,
    placements: Vec<Vec<u32>>,
    critic_input: Option<Vec<f64>>,
    baseline_option: Option<usize>,
    evaluated_indices: Option<Vec<usize>>,
    future_seeds: Option<Vec<i64>>,
}
impl Tape {
    fn indices(&self) -> Result<Vec<usize>, String> {
        let n = self.placements.first().ok_or("empty search sample")?.len();
        if self.placements.len() < 2
            || n < 2
            || self
                .placements
                .iter()
                .any(|p| p.len() != n || p.iter().any(|v| !(1..=8).contains(v)))
        {
            return Err("invalid matched placements".into());
        }
        if self.version == 1 && self.options.len() == self.placements.len() {
            return Ok((0..self.options.len()).collect());
        }
        let ix = self
            .evaluated_indices
            .as_deref()
            .ok_or("missing evaluated indices")?;
        let seeds = self.future_seeds.as_ref().ok_or("missing future seeds")?;
        if self.version != 2
            || ix.len() != self.placements.len()
            || ix.iter().collect::<HashSet<_>>().len() != ix.len()
            || ix.iter().any(|i| *i >= self.options.len())
            || seeds.len() != n
            || seeds.iter().collect::<HashSet<_>>().len() != n
            || seeds
                .iter()
                .any(|s| s.unsigned_abs() > 9_007_199_254_740_991)
        {
            return Err("invalid search tape".into());
        }
        Ok(ix.to_vec())
    }
    fn priors(&self, m: &Learner) -> Result<Vec<f64>, String> {
        let stage = if self.version == 2 {
            self.stage
        } else {
            crate::js::round(self.state.get(1).copied().unwrap_or(0.) * 35.) as u32
        };
        Ok(m.menu(
            &self.state,
            &self.options,
            self.critic_input.as_deref().unwrap_or_default(),
            1.,
            0.,
            stage,
        )?
        .rows
        .iter()
        .map(|r| r.probability)
        .collect())
    }
}
fn sum(places: &[u32]) -> f64 {
    places.iter().map(|&v| v as f64).sum()
}
fn mean(places: &[u32]) -> f64 {
    sum(places) / places.len() as f64
}
fn mass(p: &[f64], ids: &[usize]) -> Result<f64, String> {
    let n = ids.iter().map(|&i| p[i]).sum::<f64>();
    if n > 0. && n.is_finite() {
        Ok(n)
    } else {
        Err("zero evaluated probability mass".into())
    }
}
fn target(
    t: &Tape,
    ids: &[usize],
    priors: &[f64],
    baseline: usize,
    agree: bool,
) -> Result<Vec<f64>, String> {
    let reference = &t.placements[ids
        .iter()
        .position(|&i| i == baseline)
        .ok_or("unmeasured baseline option")?];
    let prior = mass(priors, ids)?;
    let mut scores = vec![];
    for places in &t.placements {
        let gains: Vec<_> = places
            .iter()
            .zip(reference)
            .map(|(&v, &r)| r as f64 - v as f64)
            .collect();
        let mid = gains.len() / 2;
        if agree && gains[..mid].iter().sum::<f64>() * gains[mid..].iter().sum::<f64>() <= 0. {
            scores.push(0.);
            continue;
        }
        let mu = if t.version == 1 {
            mean(reference) - mean(places)
        } else {
            gains.iter().sum::<f64>() / gains.len() as f64
        };
        let variance = gains.iter().map(|x| (x - mu).powi(2)).sum::<f64>()
            / (gains.len() * (gains.len() - 1)) as f64;
        scores.push(mu / (0.25 + variance).sqrt());
    }
    if t.version == 2 && scores.iter().all(|&x| x == 0.) {
        return Ok(priors.to_vec());
    }
    let weights: Vec<_> = ids
        .iter()
        .zip(scores)
        .map(|(&i, z)| priors[i] * crate::js::exp(z))
        .collect();
    let total = weights.iter().sum::<f64>();
    let mut output = priors.to_vec();
    for (&i, z) in ids.iter().zip(weights) {
        output[i] = if t.version == 2 {
            prior * (z / total)
        } else {
            z / total
        };
    }
    Ok(output)
}
fn ranked(p: &[f64], o: &[ActionOption]) -> Vec<f64> {
    let mut max: HashMap<&str, usize> = HashMap::new();
    for (i, opt) in o.iter().enumerate() {
        let b = max.entry(&opt.kind).or_insert(i);
        if p[i] > p[*b] {
            *b = i
        }
    }
    let mut result = vec![0.; p.len()];
    for (i, opt) in o.iter().enumerate() {
        let b = max[opt.kind.as_str()];
        result[if p[i] == p[b] { i } else { b }] += p[i]
    }
    result
}
fn metrics(
    t: &Tape,
    ids: &[usize],
    before: &[f64],
    after: &[f64],
    fold: usize,
    scoped: bool,
) -> Result<Value, String> {
    let a = mass(before, ids)?;
    let b = mass(after, ids)?;
    let gain = ids.iter().zip(&t.placements).fold(0., |s, (&i, p)| {
        s + (before[i] / a - after[i] / b) * mean(p)
    });
    let mut v = json!({"rootHash":t.root_hash,"fold":fold,"gain":gain,"conditionalGain":gain,"baselineEvaluatedMass":a,"fittedEvaluatedMass":b,"evaluatedMassShift":b-a,"fixedMassPlacementGain":a*gain});
    if scoped {
        let old = ranked(before, &t.options);
        let next = ranked(after, &t.options);
        let (mut low, mut high, mut a, mut b) = (0., 0., 0., 0.);
        for i in 0..old.len() {
            let delta = old[i] - next[i];
            if let Some(j) = ids.iter().position(|&n| n == i) {
                low += delta * mean(&t.placements[j]);
                high += delta * mean(&t.placements[j]);
                a += old[i];
                b += next[i];
            } else {
                low += delta.min(8. * delta);
                high += delta.max(8. * delta);
            }
        }
        v["ranked"] = json!({"low":low,"high":high,"observedMassBefore":a,"observedMassAfter":b});
    }
    Ok(v)
}
fn summary(rng: &mut crate::js::Rng, gains: &[f64]) -> Value {
    let n = gains.len();
    let mut means: Vec<_> = (0..8000)
        .map(|_| {
            (0..n)
                .map(|_| gains[(rng.next() * n as f64) as usize])
                .sum::<f64>()
                / n as f64
        })
        .collect();
    means.sort_by(f64::total_cmp);
    json!({"meanPlacementGain":gains.iter().sum::<f64>()/n as f64,"interval95":[means[200],means[7800]]})
}
pub fn search_cli(args: &[String]) -> Result<Value, String> {
    let mut base = None;
    let mut output = None;
    let mut files = vec![];
    let mut rate = 0.3;
    let mut kl = 0.01;
    let (mut paired, mut scoped, mut agree) = (false, false, false);
    for a in args {
        let (key, v) = a.split_once('=').unwrap_or((a, ""));
        match key {
            "--rl-train-search" => base = Some(v),
            "--output" => output = Some(v),
            "--search-samples" => files = v.split(',').filter(|f| !f.is_empty()).collect(),
            "--rl-rate" => rate = v.parse::<f64>().map_err(|_| "invalid rate")?,
            "--rl-target-kl" => kl = v.parse::<f64>().map_err(|_| "invalid target KL")?,
            "--search-paired-preferences" => paired = true,
            "--search-readout-only" => scoped = true,
            "--search-agreeing-futures" => agree = true,
            _ => return Err(format!("unknown search fitting argument {a}")),
        }
    }
    let m = Learner::load(Path::new(base.ok_or("missing checkpoint")?))?;
    let out = Path::new(output.ok_or("missing output")?);
    if files.is_empty()
        || !(0. ..=2.).contains(&rate)
        || rate == 0.
        || !(0. ..=0.2).contains(&kl)
        || kl == 0.
        || scoped && (!paired || m.document.get("optionReadout").is_none() || !m.factorized_actions)
        || agree && !scoped
    {
        return Err("invalid search fit options".into());
    }
    let hash = checkpoint_digest(&m.document)?;
    let mut roots = HashSet::new();
    let mut episodes = vec![];
    let mut tapes = vec![];
    let mut futures = 0;
    for path in files {
        let t: Tape =
            serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{path}: {e}"))?)
                .map_err(|e| e.to_string())?;
        let ix = t.indices()?;
        if t.checkpoint_hash != hash
            || t.root_hash.len() != 64
            || !t
                .root_hash
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || !roots.insert(t.root_hash.clone())
            || scoped
                && (t.version != 2
                    || !(1..=26).contains(&t.stage)
                    || t.state.get(16) != Some(&0.)
                    || agree && t.placements[0].len() < 4)
        {
            return Err(format!("invalid or repeated search sample {path}"));
        }
        let priors = t.priors(&m)?;
        futures += t.placements.iter().map(Vec::len).sum::<usize>();
        let d = Decision {
            state: t.state.clone(),
            options: t.options.clone(),
            critic_input: t.critic_input.as_deref().map(Into::into),
            stage: Some(t.stage),
            ..Default::default()
        };
        if paired {
            let base = t.baseline_option.ok_or("missing baseline")?;
            let actor = target(&t, &ix, &priors, base, agree)?;
            episodes.push(Episode {
                place: mean(&t.placements[ix.iter().position(|&i| i == base).unwrap()]),
                decisions: vec![Decision {
                    chosen: base,
                    actor_target: Some(actor),
                    ..d
                }],
                ..Default::default()
            });
        } else {
            for (j, &i) in ix.iter().enumerate() {
                episodes.push(Episode {
                    place: mean(&t.placements[j]),
                    decisions: vec![Decision {
                        chosen: i,
                        actor_weight: Some(priors[i]),
                        ..d.clone()
                    }],
                    ..Default::default()
                });
            }
        }
        tapes.push((t, ix, priors));
    }
    if !paired {
        let norm = episodes.len() as f64 / roots.len() as f64;
        for ep in &mut episodes {
            *ep.decisions[0].actor_weight.as_mut().unwrap() *= norm;
        }
    }
    let opts = TrainOptions {
        rate,
        target_kl: kl,
        scoped_readout_gradients: scoped,
        ..Default::default()
    };
    let fitted = train(&m, &episodes, &opts)?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    if paired && tapes.len() >= 9 {
        let mut decisions = vec![];
        for fold in 0..3 {
            let sample = episodes
                .iter()
                .enumerate()
                .filter(|(i, _)| i / 3 % 3 != fold)
                .map(|(_, e)| e.clone())
                .collect::<Vec<_>>();
            let mut fit = train(&m, &sample, &opts)?;
            let fitted = Learner::from_value(fit["model"].take())?;
            for (i, (t, ix, before)) in tapes.iter().enumerate() {
                if i / 3 % 3 == fold {
                    decisions.push(metrics(t, ix, before, &t.priors(&fitted)?, fold, scoped)?);
                }
            }
        }
        let mut rng = crate::js::Rng::new(612949);
        let values = |key: &str| {
            decisions
                .iter()
                .map(|v| v[key].as_f64().unwrap())
                .collect::<Vec<_>>()
        };
        let conditional = summary(&mut rng, &values("conditionalGain"));
        let fixed = summary(&mut rng, &values("fixedMassPlacementGain"));
        let n = decisions.len() as f64;
        let mut gains = vec![];
        let mut agreements = 0;
        for (t, ix, _) in &tapes {
            let ref_id = ix
                .iter()
                .position(|&i| Some(i) == t.baseline_option)
                .unwrap();
            let mid = t.placements[0].len() / 2;
            let halves = |i: usize, side: usize| {
                if side == 0 {
                    &t.placements[i][..mid]
                } else {
                    &t.placements[i][mid..]
                }
            };
            let best = [0, 1].map(|side| {
                (0..ix.len()).fold(ref_id, |b, i| {
                    if sum(halves(i, side)) < sum(halves(b, side)) {
                        i
                    } else {
                        b
                    }
                })
            });
            agreements += usize::from(best[0] == best[1]);
            gains.push(
                best.into_iter()
                    .enumerate()
                    .map(|(side, b)| {
                        let r = halves(ref_id, 1 - side);
                        r.iter()
                            .zip(halves(b, 1 - side))
                            .fold(0., |s, (&a, &b)| s + a as f64 - b as f64)
                            / r.len() as f64
                            / 2.
                    })
                    .sum(),
            );
        }
        let mut held = summary(&mut rng, &gains);
        held["topActionAgreement"] = json!(agreements as f64 / n);
        let audit = json!({"roots":decisions.len(),"folds":3,"meanPlacementGain":conditional["meanPlacementGain"],"interval95":conditional["interval95"],"conditionalPlacementGain":conditional,"fixedMassPlacementGain":fixed,"evaluatedMass":{"meanBaseline":values("baselineEvaluatedMass").iter().sum::<f64>()/n,"meanFitted":values("fittedEvaluatedMass").iter().sum::<f64>()/n,"meanShift":values("evaluatedMassShift").iter().sum::<f64>()/n},"heldOutFutures":held,"decisions":decisions});
        write_checkpoint(&out.join("rl-preference-cv.json"), &audit)?;
    }
    write_checkpoint(&out.join("rl-checkpoint.json"), &fitted["model"])?;
    let mut report = json!({"update":fitted["model"]["updates"],"roots":roots.len(),"futures":futures,"policyKl":fitted["policyKl"],"actorStepScale":fitted["actorStepScale"]});
    if scoped {
        report["readoutOnly"] = json!(true)
    }
    if agree {
        report["requireFutureAgreement"] = json!(true)
    }
    if paired {
        report["objective"] = json!("paired placement preferences")
    }
    Ok(report)
}
