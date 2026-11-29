use anyhow::{Context, Result, ensure};
use candle_core::{Device, Tensor};
use candle_nn::{ParamsAdamW, VarMap};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde_json::{Value, json};
use std::path::Path;
pub fn opts(
    args: &[String],
    flags: &[&str],
    keys: &[&str],
) -> Result<std::collections::HashMap<String, String>> {
    let mut iter = args.iter();
    let mut out = std::collections::HashMap::new();
    while let Some(a) = iter.next() {
        let (k, v) = a
            .split_once('=')
            .map_or((a.as_str(), None), |(k, v)| (k, Some(v)));
        ensure!(
            flags.contains(&k) || keys.contains(&k),
            "unknown argument {a}"
        );
        let v = if flags.contains(&k) {
            ensure!(v.is_none(), "unexpected argument to {k}");
            "true"
        } else {
            v.or_else(|| iter.next().map(String::as_str))
                .context("missing argument value")?
        };
        out.insert(k.into(), v.into());
    }
    Ok(out)
}
pub fn save(path: &Path, data: &Value) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let f = std::fs::File::create_new(&tmp)?;
    let res = (|| {
        let mut w = std::io::BufWriter::new(f);
        serde_json::to_writer(&mut w, data)?;
        w.flush()?;
        drop(w);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    res
}
pub fn tensor_value(t: &Tensor) -> Result<Value> {
    Ok(match t.dims().len() {
        1 => json!(t.to_vec1::<f32>()?),
        2 => json!(t.to_vec2::<f32>()?),
        _ => anyhow::bail!("invalid export dimensions"),
    })
}
pub fn seed_variables(
    vars: &VarMap,
    seed: u64,
    embeddings: &[&str],
    padding: &[&str],
) -> Result<()> {
    let mut rng = StdRng::seed_from_u64(seed);
    let map = vars.data().lock().unwrap();
    let mut keys: Vec<_> = map.keys().collect();
    keys.sort();
    for key in keys {
        let v = &map[key];
        let shape = v.dims();
        let mut values = vec![0f32; v.elem_count()];
        if key.ends_with("norm1.weight") || key.ends_with("norm2.weight") {
            values.fill(1.)
        } else if embeddings.contains(&key.as_str()) {
            for dst in values.chunks_mut(2) {
                let radius = (-2. * rng.random::<f64>().max(f64::MIN_POSITIVE).ln()).sqrt();
                let theta = std::f64::consts::TAU * rng.random::<f64>();
                dst[0] = (radius * theta.cos()) as f32;
                if dst.len() == 2 {
                    dst[1] = (radius * theta.sin()) as f32;
                }
            }
            if padding.contains(&key.as_str()) {
                values[..shape[1]].fill(0.)
            }
        } else if !key.contains("norm") {
            let width = if shape.len() == 2 {
                shape[1]
            } else {
                map.get(&key.replace(".bias", ".weight"))
                    .and_then(|w| w.dims().get(1))
                    .copied()
                    .unwrap_or(1)
            };
            let bound = 1. / (width as f32).sqrt();
            for x in &mut values {
                *x = rng.random_range(-bound..bound);
            }
        }
        v.set(&Tensor::from_vec(values, shape, &Device::Cpu)?)?;
    }
    Ok(())
}
pub fn cycle(step: usize, total: usize) -> ParamsAdamW {
    let end = total as f64 * 0.3 - 1.;
    let t = step as f64;
    let (frac, lr0, lr1, m0, m1) = if t <= end {
        (t / end, 0.002 / 25., 0.002, 0.95, 0.85)
    } else {
        (
            (t - end) / (total as f64 - 1. - end),
            0.002,
            0.002 / 25. / 10000.,
            0.85,
            0.95,
        )
    };
    let mix = |a: f64, b: f64| b + (a - b) / 2. * (1. + (std::f64::consts::PI * frac).cos());
    ParamsAdamW {
        lr: mix(lr0, lr1),
        beta1: mix(m0, m1),
        weight_decay: 0.0001,
        ..Default::default()
    }
}
pub fn round4(v: f64) -> f64 {
    (v * 10000.).round_ties_even() / 10000.
}
