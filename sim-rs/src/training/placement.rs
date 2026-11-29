//! Refit the frozen placement critic and score mirrored holdouts (fit-placement-critic.py).
use super::{Value, write_checkpoint};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Forecast {
    stage: i32,
    place: f64,
    expected_place: f64,
    features: Vec<f64>,
    #[serde(default)]
    lobby_features: Vec<f64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    label: String,
    checkpoint_sha256: String,
    critic_forecasts_by_pair: BTreeMap<i64, Vec<Forecast>>,
}
// CPython seeds MT19937 with init_by_array, then combines 27 and 26 bits per random().
struct Bootstrap {
    state: [u32; 624],
    cursor: usize,
}
impl Bootstrap {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = 19650218;
        for i in 1..624 {
            let a = state[i - 1];
            state[i] = (a ^ (a >> 30))
                .wrapping_mul(1812433253)
                .wrapping_add(i as u32)
        }
        let mut i = 1;
        for _ in 0..624 {
            let a = state[i - 1];
            state[i] = (state[i] ^ (a ^ (a >> 30)).wrapping_mul(1664525)).wrapping_add(seed);
            i += 1;
            if i == 624 {
                state[0] = state[623];
                i = 1
            }
        }
        for _ in 0..623 {
            let a = state[i - 1];
            state[i] = (state[i] ^ (a ^ (a >> 30)).wrapping_mul(1566083941)).wrapping_sub(i as u32);
            i += 1;
            if i == 624 {
                state[0] = state[623];
                i = 1
            }
        }
        state[0] = 1 << 31;
        Self { state, cursor: 624 }
    }
    fn word(&mut self) -> u32 {
        if self.cursor == 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x80000000) | (self.state[(i + 1) % 624] & 0x7fffffff);
                self.state[i] =
                    self.state[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 == 1 { 0x9908b0df } else { 0 }
            }
            self.cursor = 0
        }
        let mut y = self.state[self.cursor];
        self.cursor += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c5680;
        y ^= (y << 15) & 0xefc60000;
        y ^ (y >> 18)
    }
    fn index(&mut self, n: usize) -> usize {
        let high = (self.word() >> 5) as u64;
        let low = (self.word() >> 6) as u64;
        (((high << 26) + low) as f64 / 9007199254740992. * n as f64) as usize
    }
}
fn sum(iter: impl IntoIterator<Item = f64>) -> f64 {
    let mut total: f64 = 0.;
    let mut low = 0.;
    for x in iter {
        let next = total + x;
        low += if total.abs() >= x.abs() {
            (total - next) + x
        } else {
            (x - next) + total
        };
        total = next
    }
    total + low
}
fn predict(w: &[f64], r: &Forecast) -> f64 {
    4.5 - 3.5 * sum(w.iter().zip(&r.features).map(|(x, y)| x * y)).tanh()
}
fn fitted(base: &[f64], rows: &[Forecast]) -> Vec<f64> {
    let mut w = base.to_vec();
    let n = rows.len() as f64;
    let decay = 0.001;
    let step =
        1. / (2. * sum(rows.iter().map(|r| sum(r.features.iter().map(|x| x * x)))) / n + decay);
    for _ in 0..240 {
        let mut grad = vec![0.; w.len()];
        for r in rows {
            let v = (4.5 - predict(&w, r)) / 3.5;
            let err = (v - (4.5 - r.place) / 3.5) * (1. - v * v);
            for (d, x) in grad.iter_mut().zip(&r.features) {
                *d += err * x
            }
        }
        for (i, d) in grad.into_iter().enumerate() {
            w[i] -= step * (d / n + decay * (w[i] - base[i]))
        }
    }
    w
}
fn evaluate(
    test: &[Vec<Forecast>],
    means: &BTreeMap<i32, f64>,
    w: &[f64],
    reference: Option<&[f64]>,
) -> Value {
    let mut result = json!({});
    for (&stage, &mean) in means {
        let mut blocks = vec![];
        for pair in test {
            let rows: Vec<_> = pair.iter().filter(|r| r.stage == stage).collect();
            if !rows.is_empty() {
                blocks.push([
                    sum(rows.iter().map(|r| {
                        (reference.map_or(r.expected_place, |h| predict(h, r)) - r.place).powi(2)
                    })),
                    sum(rows.iter().map(|r| (predict(w, r) - r.place).powi(2))),
                    sum(rows.iter().map(|r| (mean - r.place).powi(2))),
                    rows.len() as f64,
                ])
            }
        }
        if blocks.is_empty() {
            continue;
        }
        let n = sum(blocks.iter().map(|b| b[3]));
        let mut rng = Bootstrap::new((14409 + stage) as u32);
        let mut boots: Vec<_> = (0..2000)
            .map(|_| {
                let selected: Vec<_> = (0..blocks.len())
                    .map(|_| blocks[rng.index(blocks.len())])
                    .collect();
                sum(selected.iter().map(|b| b[0] - b[1])) / sum(selected.iter().map(|b| b[3]))
            })
            .collect();
        boots.sort_by(f64::total_cmp);
        let rmse = |k: usize| (sum(blocks.iter().map(|b| b[k])) / n).sqrt();
        result[stage.to_string()] = json!({"observations":n,"seedPairs":blocks.len(),"referenceRmse":rmse(0),"fittedRmse":rmse(1),"stageOnlyRmse":rmse(2),"mseImprovement95":[boots[50],boots[1949]]})
    }
    result
}
pub fn placement_fit_cli(args: &[String]) -> Result<Value, String> {
    let mut it = args.iter();
    let mut paths = vec![];
    let mut lobby = false;
    let mut opponent = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--lobby-ablation" => lobby = true,
            "--held-out-opponent" => opponent = Some(it.next().ok_or("missing opponent")?.clone()),
            s if s.starts_with("--held-out-opponent=") => opponent = Some(s[20..].into()),
            s if s.starts_with("--") => return Err(format!("unknown flag {s}")),
            _ => paths.push(a),
        }
    }
    if paths.len() < 3 {
        return Err("provide checkpoint, output and reports".into());
    }
    let raw = std::fs::read(paths[0]).map_err(|e| e.to_string())?;
    let digest = format!("{:x}", Sha256::digest(&raw));
    let source: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let base: Vec<f64> =
        serde_json::from_value(source["critic"].clone()).map_err(|e| e.to_string())?;
    let mut seeds = HashSet::new();
    let mut labels = HashSet::new();
    let mut all = vec![];
    let mut splits = vec![];
    let mut width = None;
    for path in &paths[2..] {
        let r: Report = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if r.checkpoint_sha256 != digest
            || r.critic_forecasts_by_pair.len() < 16
            || !labels.insert(r.label.clone())
        {
            return Err(format!("invalid holdout report {path}"));
        }
        let mut train = vec![];
        let mut test = vec![];
        for (i, (seed, rows)) in r.critic_forecasts_by_pair.into_iter().enumerate() {
            if !seeds.insert(seed) {
                return Err("duplicate seed pair".into());
            }
            for row in &rows {
                if row.features.len() != base.len()
                    || (predict(&base, row) - row.expected_place).abs()
                        > 1e-9_f64.max(row.expected_place.abs() * 1e-9)
                {
                    return Err("mismatched critic features".into());
                }
                if lobby {
                    let n = row.lobby_features.len();
                    if n == 0 || width.is_some_and(|v| v != n) {
                        return Err("mismatched public lobby features".into());
                    }
                    width = Some(n)
                }
            }
            if opponent.as_ref() == Some(&r.label) || i % 4 == 0 {
                test.push(rows)
            } else {
                train.extend(rows)
            }
        }
        all.extend_from_slice(&train);
        splits.push((r.label, train, test))
    }
    if all.is_empty() || opponent.as_ref().is_some_and(|s| !labels.contains(s)) {
        return Err("missing training or held-out opponent".into());
    }
    let w = fitted(&base, &all);
    let mut evaluation = json!({});
    let mut ablation = json!({});
    let expand = |r: &Forecast| {
        let mut r = r.clone();
        r.features.extend_from_slice(&r.lobby_features);
        r
    };
    let expanded = lobby.then(|| {
        let mut prior = base.clone();
        prior.resize(base.len() + width.unwrap(), 0.);
        fitted(&prior, &all.iter().map(expand).collect::<Vec<_>>())
    });
    for (label, train, test) in splits {
        let train = if train.is_empty() { &all } else { &train };
        let mut stages: BTreeMap<i32, Vec<f64>> = BTreeMap::new();
        for r in train {
            stages.entry(r.stage).or_default().push(r.place)
        }
        let means = stages
            .into_iter()
            .map(|(s, v)| (s, sum(v.iter().copied()) / v.len() as f64))
            .collect();
        evaluation[&label] = evaluate(&test, &means, &w, None);
        if let Some(h) = &expanded {
            ablation[&label] = evaluate(
                &test
                    .iter()
                    .map(|rows| rows.iter().map(expand).collect())
                    .collect::<Vec<_>>(),
                &means,
                h,
                Some(&w),
            )
        }
    }
    let mut result = json!({"checkpointSha256":digest,"fitObservations":all.len(),"holdoutFraction":0.25,"criticWeights":w,"heldOut":evaluation});
    if let Some(h) = expanded {
        result["publicLobbyWeights"] = json!(h);
        result["lobbyAblation"] = ablation;
        result["heldOutOpponent"] = json!(opponent)
    }
    write_checkpoint(Path::new(paths[1]), &result)?;
    result
        .as_object_mut()
        .unwrap()
        .shift_remove("criticWeights");
    result
        .as_object_mut()
        .unwrap()
        .shift_remove("publicLobbyWeights");
    Ok(result)
}
