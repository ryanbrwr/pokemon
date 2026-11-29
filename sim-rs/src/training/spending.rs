//! Port of fit-spending-search.py ridge estimation and leave-one-root-out scoring.
use super::*;
use std::collections::HashSet;
const INTENTS: [&str; 3] = ["bank", "level", "roll"];
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    version: u32,
    games: u64,
    requested_futures: usize,
    roots: Vec<Root>,
}
#[derive(Deserialize)]
struct Root {
    seed: i64,
    stage: u32,
    seat: Value,
    features: [f64; 12],
    ranks: std::collections::HashMap<String, Vec<u32>>,
}
struct Sample {
    features: [f64; 12],
    gains: [Option<f64>; 3],
}
fn fit(samples: &[Sample], omit: Option<usize>) -> [[f64; 12]; 3] {
    std::array::from_fn(|k| {
        let mut matrix = [[0.; 13]; 12];
        for i in 0..12 {
            matrix[i][i] = 1.
        }
        let mut count = 0;
        for (idx, root) in samples.iter().enumerate() {
            if omit == Some(idx) {
                continue;
            }
            let Some(gain) = root.gains[k] else { continue };
            count += 1;
            for (i, x) in root.features.iter().enumerate() {
                for (j, y) in root.features.iter().enumerate() {
                    matrix[i][j] += x * y;
                }
                matrix[i][12] += x * gain;
            }
        }
        if count < 8 {
            return [0.; 12];
        }
        for i in 0..12 {
            let pivot = (i..12).fold(i, |best, j| {
                if matrix[j][i].abs() > matrix[best][i].abs() {
                    j
                } else {
                    best
                }
            });
            matrix.swap(i, pivot);
            let scale = matrix[i][i];
            for v in &mut matrix[i] {
                *v /= scale
            }
            let row = matrix[i];
            for (j, target) in matrix.iter_mut().enumerate() {
                if i != j {
                    let factor = target[i];
                    for (v, t) in target.iter_mut().zip(row) {
                        *v -= factor * t
                    }
                }
            }
        }
        matrix.map(|r| r[12])
    })
}
pub fn spending_fit_cli(args: &[String]) -> Result<Value, String> {
    let mut iter = args.iter();
    let mut paths = vec![];
    let mut output = None;
    let mut margin = 0.15;
    while let Some(a) = iter.next() {
        let (key, value) = a.split_once('=').unwrap_or((a, ""));
        match key {
            "--margin" | "--output" => {
                let v = if value.is_empty() {
                    iter.next().ok_or("missing option value")?
                } else {
                    value
                };
                if key == "--margin" {
                    margin = v.parse::<f64>().map_err(|_| "invalid margin")?
                } else {
                    output = Some(v)
                }
            }
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            s => paths.push(s),
        }
    }
    let path = Path::new(output.ok_or("missing output path")?);
    if !margin.is_finite() || margin < 0. {
        return Err("margin must be nonnegative".into());
    }
    let mut games = 0;
    let mut seen = HashSet::new();
    let mut samples = vec![];
    let mut counts = [0; 3];
    for path in paths {
        let input: Input = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if input.version != 1 {
            return Err("unsupported search dataset".into());
        }
        games += input.games;
        for r in input.roots {
            if !seen.insert((r.seed, r.stage, r.seat.to_string())) {
                return Err("repeated root".into());
            }
            let base = r.ranks.get("craft").ok_or("missing craft baseline")?;
            let mut gains = [None; 3];
            for (i, k) in INTENTS.iter().enumerate() {
                if let Some(b) = r.ranks.get(*k) {
                    if b.is_empty()
                        || b.len() != input.requested_futures
                        || b.len() != base.len()
                        || b.iter().chain(base).any(|v| !(1..=8).contains(v))
                    {
                        return Err("incomplete matched futures".into());
                    }
                    gains[i] = Some(
                        base.iter()
                            .zip(b)
                            .map(|(x, y)| *x as f64 - *y as f64)
                            .sum::<f64>()
                            / b.len() as f64,
                    );
                    counts[i] += 1;
                }
            }
            samples.push(Sample {
                features: r.features,
                gains,
            });
        }
    }
    if samples.is_empty() {
        return Err("no eligible decisions".into());
    }
    let mut choices = json!({});
    let mut predicted = 0.;
    let mut actual = 0.;
    for (i, r) in samples.iter().enumerate() {
        let weights = fit(&samples, Some(i));
        let mut best = None;
        for (j, gain) in r.gains.iter().enumerate() {
            if let Some(g) = gain {
                let z = dot(&weights[j], &r.features);
                if best.is_none_or(|(v, k, _)| (z, INTENTS[j]) > (v, k)) {
                    best = Some((z, INTENTS[j], *g))
                }
            }
        }
        let k = if let Some((z, k, g)) = best.filter(|v| v.0 > margin) {
            predicted += z;
            actual += g;
            k
        } else {
            "craft"
        };
        choices[k] = json!(choices[k].as_u64().unwrap_or(0) + 1);
    }
    let all = fit(&samples, None);
    let mut coefficients = json!({});
    let mut tally = json!({});
    for (i, k) in INTENTS.iter().enumerate() {
        coefficients[*k] = json!(all[i]);
        tally[*k] = json!(counts[i])
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?
    }
    write_checkpoint(
        path,
        &json!({"version":1,"margin":margin,"coefficients":coefficients}),
    )?;
    let n = samples.len() as f64;
    Ok(
        json!({"games":games,"roots":samples.len(),"samples":tally,"leaveOneRootOut":{"choices":choices,"predictedGainPerRoot":predicted/n,"observedGainPerRoot":actual/n}}),
    )
}
